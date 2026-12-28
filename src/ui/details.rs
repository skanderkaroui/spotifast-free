use super::widgets;
use crate::app::App;
use crate::free_details::{Events, Row, View};
use crate::i18n::gettext;
use crate::model::{Action, Page};
use crate::theme::{self, Icon};
use egui::Ui;

pub(super) fn menu(app: &mut App, ui: &mut fastframe_ui::MenuUi<'_>) {
    if !app.free_web_player() {
        return;
    }
    if widgets::menu_item(
        ui,
        &app.palette,
        Some(Icon::Mic),
        &gettext(app.locale, "Concerts"),
    ) {
        app.actions
            .push(Action::Open(Page::Details(View::Events(Events::Cities(
                String::new(),
            )))));
    }
    if widgets::menu_item(
        ui,
        &app.palette,
        Some(Icon::Mic),
        &gettext(app.locale, "Podcast charts"),
    ) {
        app.actions.push(Action::Open(Page::Details(View::Chart(
            "spotify:podcastcharts:regions".into(),
        ))));
    }
    if widgets::menu_item(
        ui,
        &app.palette,
        Some(Icon::Info),
        &gettext(app.locale, "Your updates"),
    ) {
        let page = Page::Details(View::Notifications(String::new()));
        app.actions.push(Action::Open(page.clone()));
        app.actions.push(Action::Reload(page));
    }
    widgets::menu_separator(ui, &app.palette);
}

pub(super) fn tour(app: &mut App, ui: &mut Ui, artist: &crate::api::models::Artist) {
    if app.free_web_player()
        && theme::pill_button(ui, &app.palette, &gettext(app.locale, "Concerts"), false).clicked()
    {
        app.actions
            .push(Action::Open(Page::Details(View::Events(Events::Tour(
                artist.id.clone(),
            )))));
    }
}

fn city_picker(app: &mut App, ui: &mut Ui) {
    ui.horizontal(|ui| {
        let mut city = app.details.city.clone();
        let input = ui.add(
            egui::TextEdit::singleline(&mut city)
                .char_limit(100)
                .desired_width((ui.available_width() - 115.0).clamp(80.0, 320.0))
                .hint_text(gettext(app.locale, "Search cities")),
        );
        if input.changed() {
            app.actions.push(Action::EditCity(city.clone()));
        }
        let search = theme::pill_button(ui, &app.palette, &gettext(app.locale, "Search"), true)
            .clicked()
            || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if search && !city.trim().is_empty() {
            app.actions
                .push(Action::Open(Page::Details(View::Events(Events::Cities(
                    city.trim().into(),
                )))));
        }
    });
    ui.add_space(12.0);
}

fn title(locale: crate::i18n::Locale, view: &View) -> std::borrow::Cow<'static, str> {
    match view {
        View::Events(_) => gettext(locale, "Concerts"),
        View::Chart(_) => gettext(locale, "Podcast charts"),
        View::Notifications(_) => gettext(locale, "Your updates"),
        View::Merch(_) => gettext(locale, "Album merch"),
        View::Episode(_) => gettext(locale, "Episode details"),
        View::Song(_) => gettext(locale, "Song info"),
        View::SimilarSongs(_) | View::RelatedEpisodes(_) => gettext(locale, "More like this"),
        View::Releases(_) => gettext(locale, "Recommended releases"),
        View::Versions { .. } => gettext(locale, "Other versions"),
    }
}

pub(super) fn item_menu(app: &mut App, ui: &mut fastframe_ui::MenuUi<'_>, uri: &str) {
    if !app.free_web_player() {
        return;
    }
    let view = if uri.starts_with("spotify:track:") {
        View::Song(uri.into())
    } else if uri.starts_with("spotify:episode:") {
        View::Episode(uri.into())
    } else {
        return;
    };
    if widgets::menu_item(
        ui,
        &app.palette,
        Some(Icon::Info),
        &title(app.locale, &view),
    ) {
        app.actions.push(Action::Open(Page::Details(view)));
    }
}

pub(super) fn show(app: &mut App, ui: &mut Ui, view: View) {
    let locale = app.locale;
    let palette = app.palette;
    if !app.free_web_player() {
        theme::subtle(ui, &palette, &gettext(locale, "Unavailable"));
        return;
    }
    let title = title(locale, &view);
    theme::text(ui, title, theme::bold(28.0), palette.text);
    ui.add_space(12.0);
    if matches!(
        view,
        View::Events(Events::Cities(_) | Events::Concerts { .. } | Events::Tour(_))
    ) {
        city_picker(app, ui);
    }
    if matches!(&view, View::Events(Events::Cities(term)) if term.is_empty()) {
        return;
    }
    let Some(entry) = app.details.get(&view) else {
        app.actions.push(Action::ReadDetails(view));
        widgets::loading_row(ui, &palette, locale);
        return;
    };
    let sheet = entry.sheet.clone();
    if entry.pending.is_some() {
        widgets::loading_row(ui, &palette, locale);
    }
    if entry.failed {
        widgets::error_row(
            ui,
            app,
            &gettext(locale, "Unavailable"),
            Some(Page::Details(view.clone())),
        );
    }
    let Some(sheet) = sheet else { return };
    if !sheet.title.is_empty() {
        theme::section_title(ui, &palette, &sheet.title);
    }
    if !sheet.description.is_empty() {
        ui.label(&sheet.description);
    }
    if sheet.rows.is_empty() && sheet.description.is_empty() {
        let empty = match view {
            View::Notifications(_) => {
                widgets::empty_state(
                    ui,
                    &palette,
                    Icon::CircleCheck,
                    &gettext(locale, "You're all caught up"),
                    "",
                );
                return;
            }
            View::Events(Events::Tour(_) | Events::Concerts { .. }) => {
                gettext(locale, "No upcoming concerts")
            }
            _ => gettext(locale, "No matches."),
        };
        theme::subtle(ui, &palette, &empty);
    }
    for (index, row) in sheet.rows.iter().enumerate() {
        ui.push_id((&view, index), |ui| render(app, ui, row));
    }
}

// Use the heart checklist's existing reads and optimistic edits, but offer
// navigation only. Unknown playlists are never reported as missing the song.
pub(crate) fn holding_playlists(
    app: &App,
    item: &crate::api::models::PlayableItem,
) -> (Vec<(String, String)>, bool) {
    let mut checks = widgets::PlaylistChecks::new(app, item);
    checks.learn(app);
    let mut playlists = app.editable_playlists();
    playlists.retain(|(id, _)| checks.mark(id) == widgets::Mark::Checked);
    (playlists, checks.has_unread())
}

fn render(app: &mut App, ui: &mut Ui, row: &Row) {
    let palette = app.palette;
    match row {
        Row::SongActions(views) => {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                for view in views {
                    let label = title(app.locale, view);
                    if theme::soft_button(ui, &palette, None, &label, false).clicked() {
                        app.actions.push(Action::Open(Page::Details(view.clone())));
                    }
                }
            });
        }
        Row::SongPlaylists(item) => {
            ui.add_space(12.0);
            ui.collapsing(gettext(app.locale, "In your playlists"), |ui| {
                let (playlists, incomplete) = holding_playlists(app, item);
                if !incomplete && playlists.is_empty() {
                    theme::subtle(ui, &palette, &gettext(app.locale, "No matches."));
                }
                for (id, title) in playlists {
                    if theme::link(ui, &title, theme::semibold(15.0), palette.text).clicked() {
                        app.actions.push(Action::Open(Page::Playlist(id)));
                    }
                }
                if incomplete {
                    if app.checking_playlists(item.uri()) {
                        widgets::loading_row(ui, &palette, app.locale);
                    } else if theme::pill_button(
                        ui,
                        &palette,
                        &gettext(app.locale, "Check remaining playlists"),
                        false,
                    )
                    .clicked()
                    {
                        app.actions.push(Action::FindInPlaylists(item.uri().into()));
                    }
                }
            });
        }
        Row::SubscribersOnly => {
            theme::subtle(
                ui,
                &palette,
                &gettext(app.locale, "Only for the podcast's subscribers"),
            );
        }
        Row::Description(text) => {
            ui.add_space(8.0);
            egui::CollapsingHeader::new(gettext(app.locale, "Description"))
                .default_open(true)
                .show(ui, |ui| {
                    ui.label(text);
                });
        }
        Row::Chapters(times) => {
            ui.collapsing(gettext(app.locale, "Podcast chapters"), |ui| {
                for time in times {
                    ui.label(time);
                }
            });
        }

        Row::Notice {
            title,
            date,
            unread,
            page,
        } => {
            ui.add_space(8.0);
            let text = if *unread {
                format!("●  {title}")
            } else {
                title.clone()
            };
            if let Some(page) = page {
                if theme::link(ui, &text, theme::semibold(15.0), palette.text).clicked() {
                    app.actions.push(Action::Open(page.clone()));
                }
            } else {
                ui.label(text);
            }
            if !date.is_empty() {
                theme::subtle(ui, &palette, date);
            }
        }
        Row::More(view) => {
            ui.add_space(8.0);
            let label = if matches!(view, View::Notifications(_)) {
                gettext(app.locale, "Load more")
            } else {
                title(app.locale, view)
            };
            if theme::pill_button(ui, &palette, &label, false).clicked() {
                app.actions.push(Action::Open(Page::Details(view.clone())));
            }
        }
        Row::Heading(name) => {
            ui.add_space(16.0);
            theme::section_title(ui, &palette, name);
        }
        Row::Link {
            title,
            subtitle,
            image,
            page,
        } => {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                // Keep titles aligned when only some results have artwork.
                let fallback = match page {
                    Page::Details(View::Events(Events::Concert(_))) => Some(Icon::Mic),
                    Page::Details(View::Chart(_)) => Some(Icon::TrendingUp),
                    Page::Show(_) if matches!(app.page(), Page::Details(View::Chart(_))) => {
                        Some(Icon::Headphones)
                    }
                    Page::Artist(_) => Some(Icon::User),
                    Page::Album(_) => Some(Icon::Disc),
                    Page::Details(View::Song(_)) => Some(Icon::Music),
                    _ => image.as_ref().map(|_| Icon::Mic),
                };
                if let Some(icon) = fallback {
                    let radius = if matches!(page, Page::Artist(_)) {
                        23.0
                    } else {
                        5.0
                    };
                    widgets::cover(ui, &palette, image.as_deref(), 46.0, radius, icon);
                }
                ui.vertical(|ui| {
                    if theme::link(ui, title, theme::semibold(15.0), palette.text).clicked() {
                        app.actions.push(Action::Open(page.clone()));
                    }
                    if !subtitle.is_empty() {
                        theme::subtle(ui, &palette, subtitle);
                    }
                });
            });
        }
        Row::Product {
            title,
            price,
            image,
            url,
        } => {
            if widgets::card(
                ui,
                app,
                image.as_deref(),
                title,
                price,
                widgets::CardCover::default(),
            )
            .clicked
            {
                app.actions.push(Action::OpenUrl(url.clone()));
            }
        }
        Row::Tickets(url) => {
            ui.add_space(12.0);
            if theme::pill_button(
                ui,
                &palette,
                &gettext(app.locale, "Find tickets on Spotify"),
                true,
            )
            .clicked()
            {
                app.actions.push(Action::OpenUrl(url.clone()));
            }
        }
    }
}

pub(super) fn album(app: &mut App, ui: &mut Ui, album: &crate::api::models::Album) {
    if !app.free_web_player() {
        return;
    }
    let Some(links) = &album.web_releases else {
        return;
    };
    let palette = app.palette;
    let locale = app.locale;
    if !links.editions.is_empty() {
        ui.add_space(12.0);
        ui.collapsing(gettext(locale, "Other versions"), |ui| {
            for release in &links.editions {
                if theme::link(ui, &release.name, theme::regular(14.0), palette.text).clicked() {
                    app.actions
                        .push(Action::Open(Page::Album(release.id.clone())));
                }
            }
        });
    }
    let view = View::Merch(album.uri.clone());
    match app.details.get(&view) {
        None => app.actions.push(Action::ReadDetails(view)),
        Some(entry) => {
            let sheet = entry.sheet.clone();
            if entry.failed {
                widgets::error_row(
                    ui,
                    app,
                    &gettext(locale, "Album merch"),
                    Some(Page::Details(view)),
                );
            }
            if let Some(sheet) = sheet
                && !sheet.rows.is_empty()
            {
                widgets::shelf(
                    ui,
                    &palette,
                    locale,
                    "album-merch",
                    &gettext(locale, "Album merch"),
                    |ui| {
                        for row in &sheet.rows {
                            render(app, ui, row);
                        }
                    },
                );
            }
        }
    }
    if !links.more.is_empty() {
        widgets::shelf(
            ui,
            &palette,
            locale,
            "album-more-by",
            &gettext(locale, "More by this artist"),
            |ui| {
                for release in &links.more {
                    let image = crate::api::models::pick_image(
                        &release.images,
                        app.art_px(widgets::CARD_ART),
                    );
                    if widgets::card(
                        ui,
                        app,
                        image,
                        &release.name,
                        release.year().unwrap_or_default(),
                        widgets::CardCover::default(),
                    )
                    .clicked
                    {
                        app.actions
                            .push(Action::Open(Page::Album(release.id.clone())));
                    }
                }
            },
        );
    }
}
