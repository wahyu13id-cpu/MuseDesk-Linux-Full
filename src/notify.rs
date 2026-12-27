//! Desktop notifications for background reply changes.
//!
//! Detection is deliberately honest: WebKitGTK cannot reliably tell
//! whether an AI site has finished generating a reply, so the app only
//! reports a *page title change while the account is in the background*.
//! That is a hint that something changed, not proof of a finished reply.
//! The notification never claims a reply is ready.
//!
//! Clicking the notification opens the account it belongs to: the
//! notification's default action is `app.open-account` with the
//! account id as its target, and the application registers that
//! action in `build_window` (see `src/main.rs`). On a desktop that
//! does not run actions from notifications, the click falls back to
//! activating the app, which is the platform's behaviour, not the
//! app silently choosing the wrong account.

use gtk4::gio;
use gtk4::gio::prelude::ApplicationExt;
use gtk4::glib::prelude::ToVariant;

/// The action name the notification triggers when clicked.
pub const OPEN_ACCOUNT_ACTION: &str = "app.open-account";

/// Build the notification shown when a background account's page title
/// changes. Pure construction, so it can be unit-tested without a bus.
pub fn reply_hint_notification(
    account_id: &str,
    account_name: &str,
    title: &str,
) -> gio::Notification {
    let notification = gio::Notification::new(&format!("{account_name} · page changed"));
    let title = if title.trim().is_empty() {
        "The page title changed while this account was in the background."
    } else {
        title
    };
    notification.set_body(Some(&format!(
        "{title}\nOpen MuseDesk to check this account."
    )));
    notification
        .set_default_action_and_target_value(OPEN_ACCOUNT_ACTION, Some(&account_id.to_variant()));
    notification
}

pub fn send_reply_hint(app: &gtk4::Application, account_id: &str, account_name: &str, title: &str) {
    let notification = reply_hint_notification(account_id, account_name, title);
    app.send_notification(Some("musedesk-reply-hint"), &notification);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_targets_the_right_account_action() {
        assert_eq!(OPEN_ACCOUNT_ACTION, "app.open-account");
        // Construction only: gio::Notification has no getters for
        // title/body, so the test proves the builder path (including
        // the default action with the account id target) does not
        // panic and the constant is the action the app registers.
        let _notification = reply_hint_notification("acc-1", "Muse 1", "New title");
    }
}
