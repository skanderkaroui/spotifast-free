//! Free-only details below the current song, without changing the queue.
use crate::{
    api::models::Track,
    app::App,
    i18n::{gettext, ngettext},
    model::{Action, Dialog, Loadable, Page},
    util,
};

pub(super) fn card(app: &mut App, ui: &mut egui::Ui, track: &Track) {
    let locale = app.locale;
    // Credits belong to the song, even when its artist has no profile.
    if track.uri.starts_with("spotify:track:") && ui.link(gettext(locale, "View credits")).clicked()
    {
        app.actions.push(Action::ShowDialog(Dialog::Credits {
            uri: track.uri.clone(),
            title: track.name.clone(),
            credits: Loadable::Loading,
        }));
    }
    let Some(artist) = track.artists.first() else {
        return;
    };
    let Some(id) = artist.id.as_deref() else {
        return;
    };
    egui::CollapsingHeader::new(gettext(locale, "About the artist"))
        .id_salt("now-artist")
        .show(ui, |ui| {
            if ui.link(&artist.name).clicked() {
                app.actions.push(Action::Open(Page::Artist(id.into())))
            }
            let ask = || Action::ReadNowArtist {
                track: track.uri.clone(),
                artist: id.into(),
            };
            match app
                .now_artist
                .as_ref()
                .filter(|(uri, _)| uri == &track.uri)
                .map(|(_, s)| s.clone())
            {
                Some(Loadable::Loaded(artist)) => {
                    if let Some(data) = &artist.web_overview {
                        if let Some(n) = data.monthly_listeners {
                            ui.weak(
                                ngettext(
                                    locale,
                                    "{count} monthly listener",
                                    "{count} monthly listeners",
                                    u32::try_from(n).unwrap_or(u32::MAX),
                                )
                                .replace("{count}", &util::format_count(n)),
                            );
                        }
                        if !data.biography.is_empty() {
                            ui.label(&data.biography);
                        }
                        super::artist_sections::goods(app, ui, data);
                    }
                }
                Some(Loadable::Failed(_)) => {
                    if ui.button(gettext(locale, "Retry")).clicked() {
                        app.actions.push(ask())
                    }
                }
                Some(Loadable::Loading) => {
                    ui.spinner();
                }
                _ if app.network_reachable => {
                    app.actions.push(ask());
                    ui.spinner();
                }
                _ => {}
            }
        });
}
