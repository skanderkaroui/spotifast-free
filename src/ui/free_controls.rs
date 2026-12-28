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
