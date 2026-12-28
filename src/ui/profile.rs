use crate::{
    app::App,
    free_profiles::Tab,
    i18n::gettext,
    model::{Action, Loadable, Page},
    theme,
};
pub(super) fn show(app: &mut App, ui: &mut egui::Ui, user: &str, tab: Tab) {
    let locale = app.locale;
    if !app.free_web_player() {
        return;
    }
    let page = Page::Profile(user.into(), tab);
    let state = app
        .public_profile
        .as_ref()
        .filter(|(p, _)| p == &page)
        .map(|(_, s)| s);
    match state {
        Some(Loadable::Loaded(profile)) => {
            let heading = match tab {
                Tab::Overview => std::borrow::Cow::Borrowed(profile.name.as_str()),
                Tab::Playlists => gettext(locale, "Public playlists"),
                Tab::Followers => gettext(locale, "Followers"),
                Tab::Following => gettext(locale, "Following"),
            };
            ui.horizontal(|ui| {
                if tab == Tab::Overview {
                    super::widgets::cover(
                        ui,
                        &app.palette,
                        profile.image.as_deref(),
                        80.0,
                        40.0,
                        theme::Icon::User,
                    );
                }
                theme::section_title(ui, &app.palette, &heading);
            });
            if tab == Tab::Overview {
                if let Some(action) = super::free_controls::person(app, ui, user) {
                    app.actions.push(action);
                }
                ui.horizontal_wrapped(|ui| {
                    for (text, n, t) in [
                        (
                            gettext(locale, "Followers"),
                            profile.followers,
                            Tab::Followers,
                        ),
                        (
                            gettext(locale, "Following"),
                            profile.following,
                            Tab::Following,
                        ),
                    ] {
                        if let Some(n) = n
                            && ui.link(format!("{text}: {n}")).clicked()
                        {
                            app.actions
                                .push(Action::Open(Page::Profile(user.into(), t)))
                        }
                    }
                });
                ui.add_space(14.0);
                if let Some(n) = profile
                    .playlist_count
                    .filter(|&n| n > profile.rows.len() as u64)
                {
                    let label = gettext(locale, "Public playlists");
                    if ui.link(format!("{label}: {n}")).clicked() {
                        app.actions
                            .push(Action::Open(Page::Profile(user.into(), Tab::Playlists)));
                    }
                } else {
                    ui.strong(gettext(locale, "Public playlists"));
                }
            }
            if profile.rows.is_empty() {
                ui.weak(gettext(locale, "Nothing to show."));
            }
            const ROW: f32 = 30.0;
            super::widgets::virtual_rows(ui, profile.rows.len(), ROW, |ui, i| {
                let (name, p) = &profile.rows[i];
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), ROW),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_height(ROW);
                        if theme::link(ui, name, theme::regular(14.0), app.palette.text).clicked() {
                            app.actions.push(Action::Open(p.clone()))
                        }
                    },
                );
            });
        }
        Some(Loadable::Failed(_)) => {
            ui.label(gettext(locale, "Could not load profile."));
            if ui.button(gettext(locale, "Retry")).clicked() {
                app.actions.push(Action::Reload(page))
            }
        }
        _ => {
            ui.spinner();
        }
    }
}
