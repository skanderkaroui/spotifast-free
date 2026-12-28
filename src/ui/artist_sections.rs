use crate::app::App;
use crate::free_artist::Overview;
use crate::i18n::gettext;
use crate::model::Action;
use crate::theme;

pub(super) fn show(app: &mut App, ui: &mut egui::Ui, overview: &Overview) {
    let locale = app.locale;
    let palette = app.palette;
    if !overview.biography.trim().is_empty() {
        ui.add_space(16.0);
        ui.collapsing(gettext(locale, "About the artist"), |ui| {
            ui.label(&overview.biography);
        });
    }
    for (key, title, rows) in [
        (
            "artist-playlists",
            gettext(locale, "Artist playlists"),
            &overview.playlists,
        ),
        (
            "artist-featuring",
            gettext(locale, "Featuring"),
            &overview.featuring,
        ),
        (
            "artist-discovered",
            gettext(locale, "Discovered on"),
            &overview.discovered,
        ),
    ] {
        if !rows.is_empty() {
            ui.add_space(16.0);
            super::widgets::shelf(ui, &palette, locale, key, &title, |ui| {
                super::home::playlist_cards(app, ui, key, rows)
            });
        }
    }
    goods(app, ui, overview);
}

pub(super) fn goods(app: &mut App, ui: &mut egui::Ui, overview: &Overview) {
    let locale = app.locale;
    let palette = app.palette;
    for (title, links) in [
        (gettext(locale, "On tour"), &overview.concerts),
        (gettext(locale, "Merch"), &overview.merch),
    ] {
        if links.is_empty() {
            continue;
        }
        ui.add_space(16.0);
        theme::section_title(ui, &palette, &title);
        for (label, url) in links {
            if ui.link(label).clicked() {
                app.actions.push(Action::OpenUrl(url.clone()));
            }
        }
    }
}
