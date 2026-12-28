use crate::{
    app::App,
    free_account::Request,
    free_controls::{Key, Status, valid_person},
    i18n::{gettext, pgettext},
    model::Action,
};

/// Following a person does not save their playlists.
pub(super) fn person(app: &App, ui: &mut egui::Ui, user: &str) -> Option<Action> {
    if !app.free_web_player() || app.user_id() == Some(user) || !valid_person(user) {
        return None;
    }
    let key = Key::Person(user.into());
    let status = app.web_account.controls.status(&key);
    match status {
        None => Some(Action::FreeAccount(Request::Control(key, None))),
        Some(Status::Failed) => ui
            .small_button(gettext(app.locale, "Retry"))
            .clicked()
            .then_some(Action::FreeAccount(Request::Control(key, None))),
        Some(Status::Ready(following) | Status::Saving(following)) => {
            let label = if following {
                pgettext(app.locale, "artist", "Unfollow")
            } else {
                pgettext(app.locale, "artist", "Follow")
            };
            ui.add_enabled(
                matches!(status, Some(Status::Ready(_))),
                egui::Button::new(label),
            )
            .clicked()
            .then_some(Action::FreeAccount(Request::Control(key, Some(!following))))
        }
        Some(Status::Reading | Status::Unavailable) => None,
    }
}

pub(super) fn taste(app: &mut App, ui: &mut fastframe_ui::MenuUi<'_>, uri: &str) {
    if !app.free_web_player() || !crate::free_taste::supported(uri) {
        return;
    }
    let key = Key::Taste(uri.to_owned());
    let status = app.web_account.controls.status(&key);
    let (text, target, enabled) = match status {
        Some(Status::Ready(excluded) | Status::Saving(excluded)) => {
            let text = if excluded {
                gettext(app.locale, "Include in your taste profile")
            } else {
                gettext(app.locale, "Exclude from your taste profile")
            };
            (
                text,
                Some(!excluded),
                matches!(status, Some(Status::Ready(_))),
            )
        }
        Some(Status::Failed) => (gettext(app.locale, "Retry"), None, true),
        Some(Status::Unavailable) => return,
        None | Some(Status::Reading) => {
            if status.is_none() {
                app.actions
                    .push(Action::FreeAccount(Request::Control(key.clone(), None)));
            }
            (gettext(app.locale, "Loading…"), None, false)
        }
    };
    if super::widgets::menu_item_enabled(ui, &app.palette, None, &text, enabled) {
        app.actions
            .push(Action::FreeAccount(Request::Control(key, target)));
    }
}
