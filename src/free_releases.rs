//! The Free artist page's release filters are separate web-player queries.
use crate::api::{
    ApiError,
    models::{Album, Page},
};
use crate::free_reads;
use serde_json::{Value, json};

pub(crate) struct Releases {
    op: &'static str,
    section: &'static str,
}
impl Releases {
    pub fn for_groups(groups: &str) -> Result<Self, ApiError> {
        let (op, section) = match groups {
            "album,single,compilation" => ("queryArtistDiscographyAll", "discography/all"),
            "album" => ("queryArtistDiscographyAlbums", "discography/albums"),
            "single" => ("queryArtistDiscographySingles", "discography/singles"),
            "compilation" => (
                "queryArtistDiscographyCompilations",
                "discography/compilations",
            ),
            "appears_on" => ("queryArtistAppearsOn", "relatedContent/appearsOn"),
            _ => return Err(ApiError::Decode("unknown release filter".into())),
        };
        Ok(Self { op, section })
    }
    pub fn query(&self, uri: &str, offset: u32) -> Value {
        if self.op == "queryArtistAppearsOn" {
            return free_reads::persisted(
                self.op,
                "9a4bb7a20d6720fe52d7b47bc001cfa91940ddf5e7113761460b4a288d18a4c1",
                json!({"uri":uri}),
            );
        }
        free_reads::persisted(
            self.op,
            "5e07d323febb57b4a56a42abbf781490e58764aa45feb6e3dc0591564fc56599",
            json!({"uri":uri,"offset":offset,"limit":20,"order":"DATE_DESC"}),
        )
    }
    pub fn parse(&self, body: &Value, offset: u32) -> Result<Page<Album>, ApiError> {
        let section = body
            .pointer(&format!("/data/artistUnion/{}", self.section))
            .ok_or_else(|| ApiError::Decode("missing artist release section".into()))?;
        let rows = section["items"]
            .as_array()
            .ok_or_else(|| ApiError::Decode("missing artist releases".into()))?;
        let items = rows
            .iter()
            .filter_map(|r| free_reads::album_header(r.pointer("/releases/items/0")?))
            .collect();
        let total = if self.op == "queryArtistAppearsOn" {
            rows.len() as u32
        } else {
            free_reads::u32_at(section, "/totalCount").unwrap_or(rows.len() as u32)
        };
        Ok(free_reads::page(items, offset, rows.len(), total))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DiscographyFilter;
    #[test]
    fn release_filters_follow_the_browsed_sections() {
        let fixtures: Value =
            serde_json::from_str(include_str!("testdata/free/artist-release-filters.json"))
                .unwrap();
        for filter in DiscographyFilter::ALL {
            let kind = Releases::for_groups(filter.groups()).unwrap();
            let q = kind.query("spotify:artist:test", 20);
            let response = &fixtures[&kind.op];
            let page = kind.parse(response, 20).unwrap();
            assert!(!page.items[0].name.is_empty());
            if filter == DiscographyFilter::AppearsOn {
                assert_eq!(q["variables"], json!({"uri":"spotify:artist:test"}));
                assert!(page.next.is_none());
            } else {
                assert_eq!(q["variables"]["offset"], 20);
                assert_eq!(q["variables"]["limit"], 20);
                assert_eq!(q["variables"]["order"], "DATE_DESC");
            }
            assert!(kind.parse(&json!({}), 0).is_err());
        }
    }
    #[test]
    fn empty_and_paged_release_lists() {
        let kind = Releases::for_groups("album").unwrap();
        let json = |items: Value| json!({"data":{"artistUnion":{"discography":{"albums":{"totalCount":4,"items":items}}}}});
        assert!(kind.parse(&json(json!([])), 0).unwrap().next.is_none());
        assert_eq!(
            kind.parse(&json(json!([{}])), 0).unwrap().next_offset(),
            Some(1)
        );
    }
}
