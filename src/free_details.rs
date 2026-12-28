//! Read-only web player pages. Keep selections and results in memory, including
//! city searches. Request identities, unlike the results, survive sign-out.
use crate::backend::ApiResult;
use crate::model::Page;
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Events(Events),
    Chart(String),
    Notifications(String),
    Song(String),
    Episode(String),
    RelatedEpisodes(String),
    Merch(String),
    SimilarSongs(String),
    Releases(String),
    Versions { album: String, track: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Events {
    Cities(String),
    Concerts { city: String, name: String },
    Tour(String),
    Concert(String),
}

#[derive(Debug)]
pub enum Row {
    Heading(String),
    SubscribersOnly,
    Description(String),
    Chapters(Vec<String>),
    SongActions(Vec<View>),
    SongPlaylists(Box<crate::api::models::PlayableItem>),
    Notice {
        title: String,
        date: String,
        unread: bool,
        page: Option<Page>,
    },
    More(View),
    Link {
        title: String,
        subtitle: String,
        image: Option<String>,
        page: Page,
    },
    Tickets(String),
    Product {
        title: String,
        price: String,
        image: Option<String>,
        url: String,
    },
}

#[derive(Debug, Default)]
pub struct Sheet {
    pub title: String,
    pub description: String,
    pub rows: Vec<Row>,
}

#[derive(Default)]
pub struct Entry {
    pub sheet: Option<Arc<Sheet>>,
    pub failed: bool,
    pub pending: Option<u64>,
}

#[derive(Default)]
pub struct State {
    pub city: String,
    entries: VecDeque<(View, Entry)>,
    serial: u64,
}

impl State {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.city.clear();
    }
    pub fn get(&self, view: &View) -> Option<&Entry> {
        self.entries.iter().find(|(v, _)| v == view).map(|v| &v.1)
    }
    pub fn begin(&mut self, view: &View, refresh: bool) -> Option<u64> {
        if matches!(view, View::Events(Events::Cities(term)) if term.is_empty()) {
            return None;
        }
        if let Some(entry) = self.get(view)
            && (!refresh || entry.pending.is_some())
        {
            return None;
        }
        let sheet = self.get(view).and_then(|e| e.sheet.clone());
        self.entries.retain(|(v, _)| v != view);
        self.serial += 1;
        self.entries.push_front((
            view.clone(),
            Entry {
                sheet,
                failed: false,
                pending: Some(self.serial),
            },
        ));
        self.entries.truncate(10);
        Some(self.serial)
    }
    pub fn finish(&mut self, serial: u64, result: ApiResult<Sheet>) {
        if let Some((_, entry)) = self
            .entries
            .iter_mut()
            .find(|(_, e)| e.pending == Some(serial))
        {
            entry.pending = None;
            entry.failed = result.is_err();
            if let Ok(sheet) = result {
                entry.sheet = Some(Arc::new(sheet));
            }
        }
    }
}

#[cfg(free_helper)]
pub async fn read(reader: &crate::web_player::Reader, view: &View) -> ApiResult<Sheet> {
    use crate::free_song_page as songs;
    let read = |query| {
        let pending = reader.query(&query);
        async move { crate::free_reads::answer(pending.await) }
    };
    match view {
        View::Events(events) => {
            crate::free_concerts::parse(events, &read(crate::free_concerts::query(events)).await?)
        }
        View::Chart(uri) => crate::free_charts::parse(&read(crate::free_charts::query(uri)).await?),
        View::Notifications(cursor) => crate::free_notifications::parse(
            &read(crate::free_notifications::query(cursor)).await?,
            cursor,
        ),
        View::Merch(uri) => {
            crate::free_album_page::merch(&read(crate::free_album_page::merch_query(uri)).await?)
        }
        View::Episode(uri) => crate::free_episode_page::read(reader, uri).await,
        View::RelatedEpisodes(uri) => crate::free_episode_page::related(
            &read(crate::free_episode_page::related_query(uri)).await?,
        ),
        View::Song(uri) => songs::song(&read(songs::song_query(uri)).await?),
        View::SimilarSongs(uri) => {
            songs::recommendations(&read(songs::similar_query(uri)).await?, false)
        }
        View::Releases(uri) => {
            songs::recommendations(&read(songs::releases_query(uri)).await?, true)
        }
        View::Versions { album, track } => songs::versions(reader, album, track).await,
    }
}

#[cfg(all(free_helper, any(feature = "demo", test)))]
pub fn demo(app: &mut crate::app::App, view: View, sheet: Sheet) {
    app.local_device_id = Some(crate::web_player::DEVICE_ID.into());
    let serial = app.details.begin(&view, true).unwrap();
    app.details.finish(serial, Ok(sheet));
    app.open(Page::Details(view));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refresh_and_account_switch_do_not_replace_visible_results_with_stale_answers() {
        let mut state = State::default();
        let v = View::Events(Events::Cities("City".into()));
        assert!(
            state
                .begin(&View::Events(Events::Cities(String::new())), false)
                .is_none()
        );
        let old = state.begin(&v, false).unwrap();
        state.clear();
        let new = state.begin(&v, false).unwrap();
        state.finish(old, Ok(Sheet::default()));
        assert_eq!(state.get(&v).unwrap().pending, Some(new));
        state.finish(new, Ok(Sheet::default()));
        let again = state.begin(&v, true).unwrap();
        state.finish(again, Err(crate::api::ApiError::RateLimited));
        let entry = state.get(&v).unwrap();
        assert!(entry.sheet.is_some() && entry.failed);
    }
}
