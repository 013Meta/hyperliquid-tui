//! Types for the Claude Messages API and agent loop.

use serde::{Deserialize, Serialize};

// ── Messages API Request ─────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct MessagesRequest {
    pub model: String,
    pub max_tokens: u32,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String, // "user" or "assistant"
    pub content: MessageContent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum MessageContent {
    Text(String),
    Blocks(Vec<ContentBlock>),
}

impl MessageContent {
    /// Extract plain text from the content, joining text blocks.
    #[allow(dead_code)]
    pub fn text(&self) -> String {
        match self {
            MessageContent::Text(s) => s.clone(),
            MessageContent::Blocks(blocks) => blocks
                .iter()
                .filter_map(|b| match b {
                    ContentBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .join(""),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ContentBlock {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
    #[serde(rename = "tool_result")]
    ToolResult {
        tool_use_id: String,
        content: String,
    },
}

// ── Messages API Response ────────────────────────────────────

#[derive(Debug, Clone, Deserialize)]
pub struct MessagesResponse {
    #[allow(dead_code)]
    pub id: String,
    pub content: Vec<ResponseBlock>,
    pub stop_reason: Option<String>,
    #[allow(dead_code)]
    pub usage: Option<Usage>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type")]
pub enum ResponseBlock {
    #[serde(rename = "text")]
    Text { text: String },
    #[serde(rename = "tool_use")]
    ToolUse {
        id: String,
        name: String,
        input: serde_json::Value,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

// ── Tool Definitions ─────────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
}

// ── Agent Channel Types ──────────────────────────────────────

/// Commands sent from the App to the Agent task.
#[derive(Debug)]
pub enum AgentCommand {
    UserMessage(String),
    /// Update the system prompt (e.g. when active asset changes).
    UpdateSystemPrompt(String),
}

/// Events sent from the Agent task back to the App.
#[derive(Debug)]
pub enum AgentEvent {
    /// A chat message to display (role, text)
    ChatMessage { role: String, text: String },
    /// Tool was called (for display)
    ToolCall { name: String, input_summary: String },
    /// Tool result came back
    ToolResult { name: String, result_summary: String },
    /// Agent is thinking / waiting for API
    Thinking(bool),
    /// Agent turn is complete
    TurnComplete,
    /// An error occurred
    Error(String),
}

// ── Chat Display ─────────────────────────────────────────────

/// A single entry in the chat history for display.
#[derive(Debug, Clone)]
pub enum ChatEntry {
    User(String),
    Assistant(String),
    ToolCall { name: String, summary: String },
    ToolResult { name: String, summary: String },
    Error(String),
    Thinking,
}
