//! Hotkey definitions and mapping.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// Actions triggered by hotkeys.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Quit,
    EnterCommandMode,
    ExitCommandMode,
    CommandSubmit,
    CommandBackspace,
    CommandChar(char),
    BuyModal,
    SellModal,
    CancelSelected,
    CancelAll,
    FlattenPosition,
    SwitchAsset(String),
    CycleAssetNext,
    CycleAssetPrev,
    SearchAsset,
    SearchChar(char),
    SearchBackspace,
    SearchSubmit,
    SearchUp,
    SearchDown,
    SearchExit,
    RefreshData,
    ToggleBotStatus,
    // Agent mode
    EnterAgentMode,
    AgentChar(char),
    AgentBackspace,
    AgentSubmit,
    AgentExit,
    AgentScrollUp,
    AgentScrollDown,
    // Bot mode
    EnterBotMode,
    BotExit,
    BotStart,
    BotStop,
    BotPause,
    BotConfirmSignal,
    BotRejectSignal,
    BotScrollUp,
    BotScrollDown,
    BotSelectPositionUp,
    BotSelectPositionDown,
    BotClosePosition,
    // Order modal
    OrderChar(char),
    OrderBackspace,
    OrderSubmit,
    OrderExit,
    OrderFieldNext,
    OrderToggleReduce,
    // Position selection
    SelectPositionUp,
    SelectPositionDown,
    // Trailing stop
    TrailPosition,
    UntrailPosition,
    // Chart timeframe
    ChartTfNext,
    ChartTfPrev,
    // Help
    ShowHelp,
    HelpDismiss,
    None,
}

/// Map a key event to an action.
pub fn map_key(key: KeyEvent, command_mode: bool, search_mode: bool, agent_mode: bool, bot_mode: bool, order_modal: bool, help_mode: bool) -> Action {
    // Help overlay: any key dismisses
    if help_mode {
        return Action::HelpDismiss;
    }

    if order_modal {
        return match key.code {
            KeyCode::Esc => Action::OrderExit,
            KeyCode::Enter => Action::OrderSubmit,
            KeyCode::Backspace => Action::OrderBackspace,
            KeyCode::Tab | KeyCode::BackTab => Action::OrderFieldNext,
            KeyCode::Char('r') if key.modifiers.contains(KeyModifiers::CONTROL) => Action::OrderToggleReduce,
            KeyCode::Char(c) => Action::OrderChar(c),
            _ => Action::None,
        };
    }

    if agent_mode && !command_mode {
        return match key.code {
            KeyCode::Esc => Action::AgentExit,
            KeyCode::Enter => Action::AgentSubmit,
            KeyCode::Backspace => Action::AgentBackspace,
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => Action::AgentScrollUp,
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => Action::AgentScrollDown,
            KeyCode::PageUp => Action::AgentScrollUp,
            KeyCode::PageDown => Action::AgentScrollDown,
            KeyCode::Char(c) => Action::AgentChar(c),
            _ => Action::None,
        };
    }

    // Command mode takes priority over bot/search so : commands work from any mode
    if command_mode {
        return match key.code {
            KeyCode::Esc => Action::ExitCommandMode,
            KeyCode::Enter => Action::CommandSubmit,
            KeyCode::Backspace => Action::CommandBackspace,
            KeyCode::Char(c) => Action::CommandChar(c),
            _ => Action::None,
        };
    }

    if bot_mode {
        return match key.code {
            KeyCode::Esc => Action::BotExit,
            KeyCode::Char(':') => Action::EnterCommandMode,
            KeyCode::Char('S') => Action::BotStart,
            KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => Action::BotClosePosition,
            KeyCode::Char('x') => Action::BotStop,
            KeyCode::Char('P') => Action::BotPause,
            KeyCode::Enter => Action::BotConfirmSignal,
            KeyCode::Char('n') => Action::BotRejectSignal,
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => Action::BotScrollUp,
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => Action::BotScrollDown,
            KeyCode::Char('j') | KeyCode::Down => Action::BotSelectPositionDown,
            KeyCode::Char('k') | KeyCode::Up => Action::BotSelectPositionUp,
            KeyCode::PageUp => Action::BotScrollUp,
            KeyCode::PageDown => Action::BotScrollDown,
            KeyCode::Char('?') => Action::ShowHelp,
            _ => Action::None,
        };
    }

    if search_mode {
        return match key.code {
            KeyCode::Esc => Action::SearchExit,
            KeyCode::Enter => Action::SearchSubmit,
            KeyCode::Backspace => Action::SearchBackspace,
            KeyCode::Up => Action::SearchUp,
            KeyCode::Down => Action::SearchDown,
            KeyCode::Tab => Action::SearchDown,
            KeyCode::BackTab => Action::SearchUp,
            KeyCode::Char(c) => Action::SearchChar(c),
            _ => Action::None,
        };
    }

    // Normal mode
    match key.code {
        KeyCode::Char('q') => Action::Quit,
        KeyCode::Char('?') => Action::ShowHelp,
        KeyCode::Char(':') => Action::EnterCommandMode,
        KeyCode::Char('/') => Action::SearchAsset,
        KeyCode::Char('@') => Action::EnterAgentMode,
        KeyCode::Char('M') => Action::EnterBotMode,
        KeyCode::Char('b') => Action::BuyModal,
        KeyCode::Char('s') => Action::SellModal,
        KeyCode::Char('x') => {
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                Action::FlattenPosition
            } else if key.modifiers.contains(KeyModifiers::SHIFT) {
                Action::CancelAll
            } else {
                Action::CancelSelected
            }
        }
        KeyCode::Char('X') => Action::CancelAll,
        KeyCode::Char('r') => Action::RefreshData,
        KeyCode::Char('t') => Action::TrailPosition,
        KeyCode::Char('T') => Action::UntrailPosition,
        KeyCode::Char(']') => Action::ChartTfNext,
        KeyCode::Char('[') => Action::ChartTfPrev,
        KeyCode::Char('j') | KeyCode::Down => Action::SelectPositionDown,
        KeyCode::Char('k') | KeyCode::Up => Action::SelectPositionUp,
        KeyCode::Tab => Action::CycleAssetNext,
        KeyCode::BackTab => Action::CycleAssetPrev,
        // Number keys for favorite assets
        KeyCode::Char(c @ '1'..='9') => {
            let idx = (c as u32 - '1' as u32) as usize;
            Action::SwitchAsset(format!("__fav_{idx}"))
        }
        KeyCode::Esc => Action::ExitCommandMode,
        _ => Action::None,
    }
}
