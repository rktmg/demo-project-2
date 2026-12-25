// SPDX-License-Identifier: GPL-3.0-only
//! Which wishes of other components are obeyed.
//!
//! `MainActivity` has to be open to every app, because the launcher starts it. So nothing that
//! arrives there may do more than show the app, unless it proves that it comes from us. Answers
//! of Android's installer, which contain an intent that we start, do not go there at all: they go
//! to `DroidDeskService`, which no other app can reach.
use std::sync::OnceLock;

/// What an intent asks the main activity for.
#[derive(Debug, PartialEq, Eq)]
pub enum Wish {
    /// Just be visible.
    Show,
    /// Start or show the Linux desktop.
    OpenDesktop,
}

/// `pass` is the text extra [`PASS_KEY`] of the intent.
pub fn wish(
    action: Option<&str>,
    home_category: bool,
    is_home_app: bool,
    pass: Option<&str>,
) -> Wish {
    match action {
        // Only our own notification knows the pass.
        Some(OPEN_ACTION) if pass == Some(self::pass()) => Wish::OpenDesktop,
        // The Home button. It exists for us only while the user has chosen us as the home app.
        Some("android.intent.action.MAIN") if home_category && is_home_app => Wish::OpenDesktop,
        _ => Wish::Show,
    }
}

pub const OPEN_ACTION: &str = "com.orailnoor.droiddesk.action.OPEN_DESKTOP";
pub const PASS_KEY: &str = "com.orailnoor.droiddesk.extra.PASS";

/// Random text that lives as long as this process and its notification.
pub fn pass() -> &'static str {
    static PASS: OnceLock<String> = OnceLock::new();
    PASS.get_or_init(|| {
        let mut bytes = [0u8; 32];
        let read = std::fs::File::open("/dev/urandom")
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes));
        if let Err(e) = read {
            // Then nothing matches, and the notification only shows the app.
            log::error!("no random numbers: {e}");
            return String::new();
        }
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    })
}

/// An answer of the installer counts only for the installation that runs.
pub fn expected_answer(running: Option<i32>, session: i32) -> bool {
    session >= 0 && running == Some(session)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strangers_can_only_show_the_app() {
        let main = Some("android.intent.action.MAIN");
        for (action, home, is_home, pass) in [
            (None, false, true, None),
            (main, false, true, None),
            (main, true, false, None),
            (Some(OPEN_ACTION), true, true, None),
            (Some(OPEN_ACTION), false, false, Some("")),
            (Some(OPEN_ACTION), false, false, Some("guess")),
            (
                Some("com.orailnoor.droiddesk.action.INSTALL_STATUS"),
                true,
                true,
                Some(self::pass()),
            ),
            (
                Some("com.orailnoor.droiddesk.action.STOP_DESKTOP"),
                false,
                true,
                Some(self::pass()),
            ),
        ] {
            assert_eq!(
                wish(action, home, is_home, pass),
                Wish::Show,
                "{action:?} {pass:?}"
            );
        }
        assert_eq!(
            wish(Some(OPEN_ACTION), false, false, Some(pass())),
            Wish::OpenDesktop
        );
        assert_eq!(wish(main, true, true, None), Wish::OpenDesktop);
        assert!(pass().len() == 64 && pass() == pass());
    }

    #[test]
    fn answers_belong_to_the_running_installation() {
        assert!(expected_answer(Some(7), 7));
        assert!(
            !expected_answer(Some(7), 8)
                && !expected_answer(None, 7)
                && !expected_answer(Some(-1), -1)
                && !expected_answer(None, -1)
        );
    }
}
