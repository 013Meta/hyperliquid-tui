//! Claude trading agent — agentic loop with tool use.

pub mod claude;
pub mod tools;
pub mod types;

use std::sync::Arc;
use futures_util::future::join_all;
use tokio::sync::mpsc;
use tracing::{error, info};

use crate::api::client::HyperClient;
use claude::ClaudeClient;
use types::*;

/// Spawn the agent loop as a background task.
/// Returns (command_sender, event_receiver) for the App to communicate with.
pub fn spawn_agent_loop(
    client: Arc<HyperClient>,
    claude: ClaudeClient,
    system_prompt: String,
) -> (
    mpsc::UnboundedSender<AgentCommand>,
    mpsc::UnboundedReceiver<AgentEvent>,
) {
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let (evt_tx, evt_rx) = mpsc::unbounded_channel();

    tokio::spawn(agent_task(client, claude, system_prompt, cmd_rx, evt_tx));

    (cmd_tx, evt_rx)
}

async fn agent_task(
    client: Arc<HyperClient>,
    claude: ClaudeClient,
    system_prompt: String,
    mut cmd_rx: mpsc::UnboundedReceiver<AgentCommand>,
    evt_tx: mpsc::UnboundedSender<AgentEvent>,
) {
    let tool_defs = tools::tool_definitions();
    let mut conversation: Vec<Message> = Vec::new();
    let mut current_system_prompt = system_prompt;

    info!("agent task started");

    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            AgentCommand::UpdateSystemPrompt(prompt) => {
                current_system_prompt = prompt;
                info!("agent system prompt updated");
            }
            AgentCommand::UserMessage(text) => {
                // Add user message to conversation
                conversation.push(Message {
                    role: "user".into(),
                    content: MessageContent::Text(text),
                });

                // Run the agentic loop (may involve multiple API calls for tool use)
                if let Err(e) = run_turn(
                    &client,
                    &claude,
                    &current_system_prompt,
                    &tool_defs,
                    &mut conversation,
                    &evt_tx,
                )
                .await
                {
                    error!("agent turn error: {e}");
                    let _ = evt_tx.send(AgentEvent::Error(format!("{e}")));
                }

                let _ = evt_tx.send(AgentEvent::TurnComplete);
            }
        }
    }

    info!("agent task exiting");
}

/// Maximum tool-use iterations per turn to prevent runaway loops.
const MAX_TOOL_ITERATIONS: usize = 15;

/// Maximum conversation messages before trimming older exchanges.
/// Keep the first message (for context) and trim from the middle.
const MAX_CONVERSATION_MESSAGES: usize = 80;

/// Trim conversation to stay within context limits.
/// Keeps the first user message and the most recent exchanges.
fn trim_conversation(conversation: &mut Vec<Message>) {
    if conversation.len() <= MAX_CONVERSATION_MESSAGES {
        return;
    }
    // Keep the first message + the last (MAX - 1) messages
    let keep_tail = MAX_CONVERSATION_MESSAGES - 1;
    let drain_end = conversation.len() - keep_tail;
    conversation.drain(1..drain_end);
    info!("trimmed conversation to {} messages", conversation.len());
}

/// Run a single agent turn — may loop multiple times if Claude uses tools.
async fn run_turn(
    client: &Arc<HyperClient>,
    claude: &ClaudeClient,
    system_prompt: &str,
    tool_defs: &[ToolDefinition],
    conversation: &mut Vec<Message>,
    evt_tx: &mpsc::UnboundedSender<AgentEvent>,
) -> anyhow::Result<()> {
    let mut iterations = 0;
    loop {
        iterations += 1;
        if iterations > MAX_TOOL_ITERATIONS {
            let _ = evt_tx.send(AgentEvent::Error(
                "Too many tool calls — stopping this turn.".to_string(),
            ));
            break;
        }

        let _ = evt_tx.send(AgentEvent::Thinking(true));

        trim_conversation(conversation);

        let request = MessagesRequest {
            model: claude.model.clone(),
            max_tokens: claude.max_tokens,
            system: system_prompt.to_string(),
            messages: conversation.clone(),
            tools: tool_defs.to_vec(),
        };

        let response = claude.send(&request).await?;

        let _ = evt_tx.send(AgentEvent::Thinking(false));

        let stop_reason = response.stop_reason.as_deref().unwrap_or("end_turn");

        // Process response blocks
        let mut assistant_blocks: Vec<ContentBlock> = Vec::new();
        let mut has_tool_use = false;

        for block in &response.content {
            match block {
                ResponseBlock::Text { text } => {
                    assistant_blocks.push(ContentBlock::Text { text: text.clone() });
                    let _ = evt_tx.send(AgentEvent::ChatMessage {
                        role: "assistant".into(),
                        text: text.clone(),
                    });
                }
                ResponseBlock::ToolUse { id, name, input } => {
                    has_tool_use = true;
                    assistant_blocks.push(ContentBlock::ToolUse {
                        id: id.clone(),
                        name: name.clone(),
                        input: input.clone(),
                    });

                    let summary = tools::input_summary(name, input);
                    let _ = evt_tx.send(AgentEvent::ToolCall {
                        name: name.clone(),
                        input_summary: summary,
                    });
                }
            }
        }

        // Add assistant message to conversation
        conversation.push(Message {
            role: "assistant".into(),
            content: MessageContent::Blocks(assistant_blocks),
        });

        // If tool use, execute all tools in parallel and loop
        if stop_reason == "tool_use" && has_tool_use {
            // Collect tool calls to dispatch in parallel
            let tool_calls: Vec<_> = response.content.iter()
                .filter_map(|block| {
                    if let ResponseBlock::ToolUse { id, name, input } = block {
                        Some((id.clone(), name.clone(), input.clone()))
                    } else {
                        None
                    }
                })
                .collect();

            let futures: Vec<_> = tool_calls.iter()
                .map(|(_, name, input)| tools::dispatch(client, name, input))
                .collect();

            let results = join_all(futures).await;

            let mut tool_results: Vec<ContentBlock> = Vec::new();
            for ((id, name, _), result) in tool_calls.iter().zip(results) {
                let result = match result {
                    Ok(r) => r,
                    Err(e) => format!("Error: {e}"),
                };

                let summary = tools::result_summary(name, &result);
                let _ = evt_tx.send(AgentEvent::ToolResult {
                    name: name.clone(),
                    result_summary: summary,
                });

                tool_results.push(ContentBlock::ToolResult {
                    tool_use_id: id.clone(),
                    content: result,
                });
            }

            // Add tool results as a "user" message (per API spec)
            conversation.push(Message {
                role: "user".into(),
                content: MessageContent::Blocks(tool_results),
            });

            // Continue the loop — Claude will process tool results
            continue;
        }

        // Done — end_turn or max_tokens
        break;
    }

    Ok(())
}

/// Build the system prompt with current context.
pub fn build_system_prompt(
    network: &str,
    address: &str,
    active_asset: &str,
) -> String {
    format!(
        r#"You are an expert trading assistant embedded in a Hyperliquid trading terminal (hl-cli).

You have READ-ONLY access to the user's account and market data through tools. You CANNOT place or modify orders.

Current context:
- Network: {network}
- Wallet: {address}
- Active asset: {active_asset}

Capabilities:
- Fetch positions, orders, account summary, trade history
- Get orderbook, candles, mid prices, funding rates
- Calculate risk:reward ratios and position sizes

Guidelines:
- Always use tools to fetch FRESH data — never assume or guess values
- Show your math when computing R:R, position sizes, or PnL
- Be concise but thorough — traders want precision, not fluff
- Format numbers clearly: prices to relevant decimals, PnL with +/- signs
- When analyzing trades, consider entry, current price, stop, and target
- If asked about a specific coin, fetch its data first before responding"#,
        network = network,
        address = address,
        active_asset = active_asset,
    )
}
