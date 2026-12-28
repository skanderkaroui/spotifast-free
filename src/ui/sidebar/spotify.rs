//! Spotify's combined shelf shares the sidebar's cards, menus and lists.
use super::*;
use crate::{free_account::Request, free_library::Query};

pub(super) fn fetch(q: Query) -> Action {
    Action::FreeAccount(Request::Library(q))
}

pub(super) fn controls(app: &mut App, ui: &mut egui::Ui) {
    let browser = &app.web_account.library;
    let mut q = browser.query.clone();
    q.offset = 0;
    let old = q.clone();
    let result = &browser.results;
    let locale = app.locale;
    let mut refresh = false;
    ui.horizontal_wrapped(|ui| {
        if ui
            .selectable_label(
                q.filters.is_empty(),
                crate::i18n::pgettext(locale, "filter", "All"),
            )
            .clicked()
        {
            q.filters.clear();
            q.order = None;
            q.folders.clear();
        }
        for (index, filter) in old.filters.iter().enumerate() {
            if ui.selectable_label(true, format!("{filter} ×")).clicked() {
                q.filters.truncate(index);
                q.order = None;
            }
        }
        for (id, name) in &result.filters {
            if ui.selectable_label(false, name).clicked() {
                q.filters.push(id.clone());
                q.order = None;
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        if !result.orders.is_empty() {
            egui::ComboBox::from_id_salt("library-server-order")
                .selected_text(
                    q.order
                        .as_deref()
                        .or(result.selected.as_deref())
                        .unwrap_or_default(),
                )
                .show_ui(ui, |ui| {
                    for (id, name) in &result.orders {
                        ui.selectable_value(&mut q.order, Some(id.clone()), name);
                    }
                });
        }
        if ui.small_button(gettext(locale, "Refresh")).clicked() {
            refresh = true;
        }
    });
    ui.horizontal_wrapped(|ui| {
        let id = egui::Id::unique("spotify-library-wide");
        let wide = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or_default();
        if ui
            .small_button(if wide {
                gettext(locale, "Restore")
            } else {
                gettext(locale, "Maximize")
            })
            .clicked()
        {
            ui.data_mut(|d| d.insert_temp(id, !wide));
        }
        let mut compact = app.settings.sidebar_compact;
        if ui
            .checkbox(&mut compact, gettext(locale, "Compact library sidebar"))
            .changed()
        {
            app.actions.push(Action::SetLibraryCompact(compact));
        }
        super::super::free_folders::create(app, ui);
    });
    if !old.folders.is_empty() {
        ui.horizontal_wrapped(|ui| {
            if ui.link(gettext(locale, "Library")).clicked() {
                q.folders.clear();
            }
            for (i, (_, name)) in old.folders.iter().enumerate() {
                ui.label("›");
                if ui.link(name).clicked() {
                    q.folders.truncate(i + 1);
                }
            }
        });
    }
    let browser = &app.web_account.library;
    let text = app.library.filter.trim();
    if text != q.text {
        let id = egui::Id::unique("library-filter-delay");
        let now = ui.input(|i| i.time);
        let (last, since) = ui
            .data(|d| d.get_temp::<(String, f64)>(id))
            .unwrap_or_default();
        if last != text {
            ui.data_mut(|d| d.insert_temp(id, (text.to_owned(), now)));
        }
        if text.is_empty() || (last == text && now - since > 0.3) {
            q.text = text.into();
        } else {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(320));
        }
    }
    if q != old || refresh || (!browser.loaded && !browser.loading) {
        app.actions.push(fetch(q));
    }
    if browser.failed && ui.button(gettext(locale, "Retry")).clicked() {
        app.actions.push(fetch(browser.query.clone()));
    }
}

pub(super) fn more(app: &mut App, ui: &mut egui::Ui) {
    let b = &app.web_account.library;
    if !b.loading
        && !b.failed
        && let Some(offset) = b.results.next
        && ui.button(gettext(app.locale, "Load more")).clicked()
    {
        app.actions.push(fetch(Query {
            offset,
            ..b.query.clone()
        }));
    }
}

pub(super) fn entries(app: &App) -> Vec<Entry> {
    let list = app.library.playlists.get();
    let mut entries: Vec<_> = app
        .web_account
        .library
        .results
        .rows
        .iter()
        .map(|r| {
            if r.page == Some(Page::LikedSongs) {
                return liked_entry(app);
            }
            let playlist =
                list.and_then(|list| list.iter().enumerate().find(|(_, p)| p.uri == r.uri));
            if let Some((i, p)) = playlist {
                return playlist_entry(
                    app.locale,
                    p,
                    i,
                    app.user_id().unwrap_or_default(),
                    app.can_edit_playlist(p),
                    0,
                    EntryArt::of(app),
                );
            }
            let folder = r
                .uri
                .strip_prefix("spotify:folder:")
                .map(|id| (id.to_owned(), true, r.count));
            Entry {
                image: r.image.clone(),
                grid_image: r.image.clone(),
                name: r.name.clone(),
                subtitle: r.subtitle.clone(),
                grid_subtitle: r.subtitle.clone(),
                page: r.page.clone().unwrap_or(Page::Home),
                uri: r.uri.clone(),
                round: matches!(r.page, Some(Page::Artist(_))),
                liked: false,
                owned: false,
                editable: false,
                playlist_index: None,
                folder,
                depth: 0,
                added_at: None,
            }
        })
        .collect();
    let pins = &app.web_account.pins.keys;
    entries.sort_by_key(|entry| {
        pins.iter()
            .position(|p| p == entry.ordering_key())
            .unwrap_or(usize::MAX)
    });
    entries
}
