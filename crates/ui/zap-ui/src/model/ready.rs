//! The reasons of a verdict in the UI's language.

use gpui::SharedString;
use zap_protocol::CommandId;
use zap_protocol::ready::{ReadyCause, ReadyFix, ReadyReason};

use crate::i18n::{Language, language};

/// What kind of reason it is, in two or three words.
pub fn cause(cause: ReadyCause) -> SharedString {
    match cause {
        ReadyCause::Error => t!("ready-error"),
        ReadyCause::Code => t!("ready-code"),
        ReadyCause::Target => t!("ready-target"),
        ReadyCause::Open => t!("ready-open"),
        ReadyCause::Unrouted => t!("ready-unrouted"),
        ReadyCause::Pins => t!("ready-pins"),
        ReadyCause::NoPart => t!("ready-no-part"),
        ReadyCause::Number => t!("ready-number"),
        ReadyCause::Ratings => t!("ready-ratings"),
        ReadyCause::Unknown => t!("ready-unknown"),
        ReadyCause::Limits => t!("ready-limits"),
        ReadyCause::Waiver => t!("ready-waiver"),
        ReadyCause::Look => t!("ready-look"),
    }
}

/// Why it blocks, or why to look.
pub fn why(reason: &ReadyReason) -> SharedString {
    match reason.cause {
        ReadyCause::Error => t!("ready-error-why"),
        ReadyCause::Code => t!("ready-code-why"),
        ReadyCause::Target => t!("ready-target-why"),
        ReadyCause::Open => t!("ready-open-why"),
        ReadyCause::Unrouted => t!("ready-unrouted-why"),
        ReadyCause::Pins => t!("ready-pins-why"),
        ReadyCause::NoPart => t!("ready-no-part-why"),
        ReadyCause::Number => t!("ready-number-why"),
        ReadyCause::Ratings => t!("ready-ratings-why"),
        ReadyCause::Unknown => t!("ready-unknown-why"),
        ReadyCause::Limits => t!("ready-limits-why"),
        ReadyCause::Waiver => t!("ready-waiver-why"),
        ReadyCause::Look => t!("ready-look-why"),
    }
}

/// What to do. The engine says it for the thing at hand, in English and for a command line; in another language, and where a
/// button does it, stands what helps against the cause.
pub fn todo(reason: &ReadyReason) -> SharedString {
    if language() == Language::English && reason.fixes.is_empty() {
        return reason.todo.clone().into();
    }
    match reason.cause {
        ReadyCause::Error => t!("ready-error-do"),
        ReadyCause::Code => t!("ready-code-do"),
        ReadyCause::Target => t!("ready-target-do"),
        ReadyCause::Open => t!("ready-open-do"),
        ReadyCause::Unrouted => t!("ready-unrouted-do"),
        ReadyCause::Pins => t!("ready-pins-do"),
        ReadyCause::NoPart => t!("ready-no-part-do"),
        ReadyCause::Number => t!("ready-number-do"),
        ReadyCause::Ratings => t!("ready-ratings-do"),
        ReadyCause::Unknown => t!("ready-unknown-do"),
        ReadyCause::Limits => t!("ready-limits-do"),
        ReadyCause::Waiver => t!("ready-waiver-do"),
        ReadyCause::Look => t!("ready-look-do"),
    }
}

/// The word on the button of `fix`; `None` for a command this program does not know.
pub fn fix(fix: &ReadyFix) -> Option<(CommandId, SharedString)> {
    let command = CommandId::ALL.into_iter().find(|c| c.id() == fix.command)?;
    let arg = |name: &str| fix.args.get(name).and_then(|v| v.as_str()).unwrap_or_default();
    let label = match command {
        CommandId::EditParts => t!("fix-set", param = arg("param"), value = arg("value")),
        CommandId::Solve if arg("of") == "parts" => t!("fix-parts"),
        CommandId::SetOrder if !fix.args.is_empty() => {
            let parts = fix.args.get("by_hand").and_then(|v| v.as_array());
            let parts: Vec<&str> = parts.into_iter().flatten().filter_map(|v| v.as_str()).collect();
            t!("fix-by-hand", parts = parts.join(", "))
        }
        _ => super::commands::menu_title(command),
    };
    Some((command, label))
}
