//! Acceptance matrix: every Free/Premium difference in `capabilities`,
//! checked through the app's real paths for both plans.
#![cfg(target_os = "macos")]

use super::*;
use crate::web_player::{AD_URI, DEVICE_ID};

const SONG: &str = "spotify:track:a";

fn app_for(name: &str, free: bool, uri: &str) -> App {
    let root = std::env::temp_dir().join(format!(
        "spotifast-matrix-{name}-{free}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&root);
    let mut app = App::new(
        &Waker::default(),
        AppDirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        },
        Settings::default(),
        AppOptions {
            media_controls: false,
            restore_sign_in: false,
            tray: false,
            autostart: false,
        },
    );
    app.reveal_theme_changes = false;
    app.handle_playback(LocalPlayback::Ready {
        device_id: if free { DEVICE_ID } else { "local" }.into(),
    });
    app.handle_local(playing(uri, 1));
    app.backend.take_player_commands();
    app
}

fn playing(uri: &str, sequence: u64) -> LocalState {
    LocalState {
        connected: true,
        playback: Playback::Playing,
        track: Some(crate::player::LocalTrack {
            uri: uri.into(),
            title: "song".into(),
            duration_ms: 200_000,
            ..Default::default()
        }),
        track_sequence: sequence,
        ..LocalState::default()
    }
}

fn run(app: &mut App, action: Action) -> Vec<PlayerCommand> {
    app.actions.push(action);
    app.apply_actions(&egui::Context::default());
    app.backend.take_player_commands()
}

fn both(name: &str, check: impl Fn(bool, &mut App)) {
    for free in [true, false] {
        let mut app = app_for(name, free, SONG);
        check(free, &mut app);
        app.backend.shutdown();
    }
}

#[test]
fn now_artist_discards_an_old_track_answer_and_never_runs_on_premium() {
    both("now-artist", |free, app| {
        for uri in [SONG, "spotify:track:other"] {
            assert!(
                run(
                    app,
                    Action::ReadNowArtist {
                        track: uri.into(),
                        artist: "artist".into()
                    }
                )
                .is_empty()
            );
        }
        if !free {
            assert!(app.now_artist.is_none());
            return;
        }
        app.handle_api(ApiResponse::NowArtist {
            track: SONG.into(),
            result: Err(crate::api::ApiError::NotSignedIn),
        });
        assert!(
            matches!(&app.now_artist,Some((key,Loadable::Loading)) if key=="spotify:track:other")
        );
    });
}

#[test]
fn free_credits_belong_to_the_song_whose_menu_was_opened() {
    both("song-credits", |free, app| {
        let action = |uri: &str| {
            Action::ShowDialog(Dialog::Credits {
                uri: uri.into(),
                title: "Song".into(),
                credits: Loadable::Loading,
            })
        };
        assert!(run(app, action(SONG)).is_empty());
        if !free {
            assert!(!matches!(app.dialog, Some(Dialog::Credits { .. })));
            return;
        }
        let second = "spotify:track:b";
        assert!(run(app, action(second)).is_empty());
        app.handle_api(ApiResponse::TrackCredits {
            uri: SONG.into(),
            result: Err(crate::api::ApiError::NotSignedIn),
        });
        assert!(
            matches!(&app.dialog, Some(Dialog::Credits {uri, credits: Loadable::Loading, ..}) if uri == second)
        );
        app.handle_api(ApiResponse::TrackCredits {
            uri: second.into(),
            result: Err(crate::api::ApiError::NotSignedIn),
        });
        assert!(matches!(
            &app.dialog,
            Some(Dialog::Credits {
                credits: Loadable::Failed(_),
                ..
            })
        ));
    });
}

#[test]
fn play_context_from_a_song() {
    both("play-view", |free, app| {
        let sent = run(
            app,
            Action::PlayFromRow {
                context: RowContext::View {
                    uris: vec!["spotify:track:b".to_string(), SONG.to_string()].into(),
                    context_uri: "spotify:playlist:p".into(),
                    editable_playlist: None,
                },
                uri: SONG.into(),
                index: 1,
            },
        );
        let Some(PlayerCommand::Load(spec)) = sent.last() else {
            panic!("free={free}: expected a load, got {sent:?}");
        };
        if free {
            assert_eq!(spec.context_uri.as_deref(), Some("spotify:playlist:p"));
            assert_eq!(spec.offset_uri.as_deref(), Some(SONG));
        } else {
            assert!(spec.context_uri.is_none(), "{spec:?}");
            assert!(spec.uris.contains(&SONG.to_string()), "{spec:?}");
        }
    });
    both("play-context", |free, app| {
        let sent = run(
            app,
            Action::PlayFromRow {
                context: RowContext::Context {
                    uri: "spotify:album:x".into(),
                    editable_playlist: None,
                },
                uri: SONG.into(),
                index: 0,
            },
        );
        let Some(PlayerCommand::Load(spec)) = sent.last() else {
            panic!("free={free}: expected a load, got {sent:?}");
        };
        assert_eq!(spec.context_uri.as_deref(), Some("spotify:album:x"));
        assert_eq!(spec.offset_uri.as_deref(), Some(SONG));
    });
}

#[test]
fn transport_controls_reach_both_engines() {
    both("transport", |free, app| {
        let next = run(app, Action::Next);
        assert!(
            next.iter().any(|c| matches!(c, PlayerCommand::Next)),
            "free={free}"
        );
        let prev = run(app, Action::Previous);
        assert!(
            prev.iter().any(|c| matches!(c, PlayerCommand::Previous)),
            "free={free}"
        );
        let seek = run(app, Action::Seek(5_000));
        assert!(
            seek.iter().any(|c| matches!(c, PlayerCommand::Seek(5_000))),
            "free={free}"
        );
        let shuffle = run(app, Action::SetShuffle(true));
        assert!(
            shuffle
                .iter()
                .any(|c| matches!(c, PlayerCommand::Shuffle(true))),
            "free={free}"
        );
        let repeat = run(app, Action::SetRepeat(RepeatMode::Track));
        assert!(
            repeat
                .iter()
                .any(|c| matches!(c, PlayerCommand::Repeat(RepeatMode::Track))),
            "free={free}"
        );
    });
}

#[test]
fn transport_is_blocked_during_a_free_ad() {
    let mut app = app_for("ad-transport", true, AD_URI);
    for action in [Action::Next, Action::Previous, Action::Seek(5_000)] {
        assert!(run(&mut app, action).is_empty());
    }
    app.backend.shutdown();
}

#[test]
fn free_skip_next_restriction_blocks_next() {
    let mut app = app_for("restrict-next", true, SONG);
    let mut state = playing(SONG, 1);
    state.restrictions.skip_next = true;
    app.handle_local(state);
    app.backend.take_player_commands();
    let sent = run(&mut app, Action::Next);
    assert!(
        !sent.iter().any(|c| matches!(c, PlayerCommand::Next)),
        "{sent:?}"
    );
    app.backend.shutdown();
}

/// Live run on 0.13.2: Previous straight after Next on a list's first song
/// was dropped, because Spotify's state for the skipped-to song (allowing
/// it) had not arrived and the first song's "no previous track" still held.
#[test]
fn free_previous_right_after_next_is_not_held_by_the_old_song() {
    let mut app = app_for("prev-after-next", true, SONG);
    let mut first = playing(SONG, 1);
    first.restrictions.skip_prev = true;
    app.handle_local(first);
    app.backend.take_player_commands();
    assert!(
        run(&mut app, Action::Previous).is_empty(),
        "the first song itself has no previous"
    );
    let sent = run(&mut app, Action::Next);
    assert!(
        sent.iter().any(|c| matches!(c, PlayerCommand::Next)),
        "{sent:?}"
    );
    let sent = run(&mut app, Action::Previous);
    assert!(
        sent.iter().any(|c| matches!(c, PlayerCommand::Previous)),
        "{sent:?}"
    );
    app.backend.shutdown();
}

/// Live run on 0.14.0: Spotify's report for the song just skipped from,
/// still saying "no previous track", came in after Next. It must not hold
/// Previous again before the skipped-to song's own report arrives.
#[test]
fn free_previous_is_not_held_by_a_late_report_for_the_skipped_from_song() {
    let mut app = app_for("prev-late-report", true, SONG);
    let mut first = playing(SONG, 1);
    first.restrictions.skip_prev = true;
    app.handle_local(first.clone());
    app.backend.take_player_commands();
    run(&mut app, Action::Next);
    // The skipped-from song's report, late.
    app.handle_local(first);
    app.backend.take_player_commands();
    let sent = run(&mut app, Action::Previous);
    assert!(
        sent.iter().any(|c| matches!(c, PlayerCommand::Previous)),
        "{sent:?}"
    );
    app.backend.shutdown();
}

#[test]
fn free_next_right_after_previous_is_not_held_by_the_old_song() {
    let mut app = app_for("next-after-prev", true, SONG);
    let mut last = playing(SONG, 1);
    last.restrictions.skip_next = true;
    app.handle_local(last);
    app.backend.take_player_commands();
    run(&mut app, Action::Previous);
    let sent = run(&mut app, Action::Next);
    assert!(
        sent.iter().any(|c| matches!(c, PlayerCommand::Next)),
        "{sent:?}"
    );
    app.backend.shutdown();
}

/// Live run on 0.14.1: Next pressed right after a playlist started, before
/// Spotify's first report for it. The app still knew the song before the
/// playlist, so the playlist's first song ("no previous track") reported
/// late looked like news and held Previous.
#[test]
fn free_previous_is_not_held_when_next_beats_the_new_lists_first_report() {
    let mut app = app_for("prev-before-first-report", true, SONG);
    app.handle_local(playing(SONG, 1));
    app.backend.take_player_commands();
    run(&mut app, Action::Next);
    // The newly loaded list's first song, reported after Next was sent.
    let mut first_of_list = playing("spotify:track:00000000000000000000aa", 1);
    first_of_list.restrictions.skip_prev = true;
    app.handle_local(first_of_list);
    app.backend.take_player_commands();
    let sent = run(&mut app, Action::Previous);
    assert!(
        sent.iter().any(|c| matches!(c, PlayerCommand::Previous)),
        "{sent:?}"
    );
    app.backend.shutdown();
}

#[test]
fn volume_is_sent_and_saved_only_for_premium() {
    for action in [
        Action::SetVolume(40),
        Action::VolumeBy(-10),
        Action::ToggleMute,
    ] {
        both("volume", |free, app| {
            app.settings.volume = 20_000;
            let sent = run(app, action.clone());
            let Some(PlayerCommand::Volume(level)) =
                sent.iter().find(|c| matches!(c, PlayerCommand::Volume(_)))
            else {
                panic!("free={free} {action:?}: no volume sent, got {sent:?}");
            };
            let expected = if free { 20_000 } else { *level };
            assert_eq!(app.settings.volume, expected, "free={free} {action:?}");
        });
    }
}

#[test]
fn add_to_queue() {
    both("queue-add", |free, app| {
        app.local.playback = Playback::Stopped;
        let sent = run(
            app,
            Action::AddToQueue {
                uri: "spotify:track:b".into(),
                label: "b".into(),
            },
        );
        if free {
            assert!(
                matches!(sent.as_slice(), [PlayerCommand::AddToQueue(u)] if u == "spotify:track:b"),
                "{sent:?}"
            );
        } else {
            // Premium with no active local playback writes through the Web API.
            assert!(sent.is_empty(), "{sent:?}");
            assert!(!app.backend.take_queue_requests().is_empty());
        }
    });
    both("queue-many", |free, app| {
        let sent = run(
            app,
            Action::QueueMany {
                songs: vec![
                    ("spotify:track:b".into(), "b".into()),
                    ("spotify:track:c".into(), "c".into()),
                ],
            },
        );
        let added: Vec<_> = sent
            .iter()
            .filter_map(|c| match c {
                PlayerCommand::AddToQueue(u) => Some(u.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(added, ["spotify:track:b", "spotify:track:c"], "free={free}");
    });
}

/// Both plans edit the queue. librespot clears and re-adds; the Free web
/// player gets one edit naming the songs before and after.
#[test]
fn queue_edits_reach_the_engine_that_plays() {
    let uri = |id: &str| format!("spotify:track:{id}");
    both("queue-edit", |free, app| {
        let fill = |app: &mut App| {
            app.manual_queue = vec![uri("b"), uri("c")];
            app.queue = Loadable::Loaded(Queue {
                currently_playing: None,
                queue: ["b", "c", "d"]
                    .map(|id| {
                        PlayableItem::Track(Track {
                            uri: uri(id),
                            ..Default::default()
                        })
                    })
                    .to_vec(),
            });
        };
        let edit = |after: &[&str]| PlayerCommand::EditQueue {
            before: vec![uri("b"), uri("c")],
            after: after.iter().map(|id| uri(id)).collect(),
        };
        fill(app);
        assert!(app.can_clear_queue() && app.queue_locally_reorderable());
        assert!(app.can_remove_from_queue(1));
        assert!(!app.can_remove_from_queue(2), "the playlist's own row");

        let sent = run(app, Action::MoveInQueue { from: 0, to: 2 });
        if free {
            assert_eq!(sent, [edit(&["c", "b"])]);
        } else {
            assert_eq!(sent[0], PlayerCommand::ClearQueue);
            assert_eq!(sent.len(), 3, "{sent:?}");
        }

        fill(app);
        let rows = vec![(0, uri("b"))];
        let sent = run(app, Action::RemoveFromQueue { rows });
        if free {
            assert_eq!(sent, [edit(&["c"])]);
        } else {
            assert_eq!(sent[0], PlayerCommand::ClearQueue);
        }

        fill(app);
        let sent = run(app, Action::ClearQueue);
        if free {
            assert_eq!(sent, [edit(&[])]);
        } else {
            assert_eq!(sent, [PlayerCommand::ClearQueue]);
        }
    });
}

/// Spotify can hold queue edits, as it does during an ad: Free then offers
/// none and sends none.
#[test]
fn a_held_free_queue_is_not_edited() {
    let mut app = app_for("queue-held", true, SONG);
    app.local.restrictions.queue_edit = true;
    app.manual_queue = vec!["spotify:track:b".into()];
    assert!(!app.queue_locally_reorderable());
    let sent = run(&mut app, Action::MoveInQueue { from: 0, to: 1 });
    assert!(sent.is_empty(), "{sent:?}");
    app.backend.shutdown();
}

/// Live, 2026-10-26: a Free sign-in read its Made For shelf through the web
/// player, yet Home kept its placeholders. The helper became ready after
/// Home asked, which asked again, and the first answer was dropped as
/// stale while the second never came.
#[test]
fn a_free_home_shows_its_made_for_you_shelf() {
    let root = std::env::temp_dir().join(format!("spotifast-free-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut app = App::new(
        &Waker::default(),
        AppDirs {
            config: root.join("config"),
            state: root.join("state"),
            cache: root.join("cache"),
        },
        Settings::default(),
        AppOptions {
            media_controls: false,
            restore_sign_in: false,
            tray: false,
            autostart: false,
        },
    );
    app.load_home(false);
    let asked = app.home.made_for_you_generation;
    app.handle_playback(LocalPlayback::Ready {
        device_id: DEVICE_ID.into(),
    });
    let body: serde_json::Value =
        serde_json::from_str(include_str!("../testdata/free/home.json")).unwrap();
    let (made_for_you, top_mixes) = crate::free_reads::home_shelves(&body).unwrap();
    for generation in [asked, app.home.made_for_you_generation] {
        app.handle_api(ApiResponse::MadeForYou {
            generation,
            personalized: true,
            result: Ok(made_for_you.clone()),
            top_mixes: Ok(top_mixes.clone()),
        });
    }
    let shown: Vec<_> = app
        .home
        .made_for_you
        .get()
        .expect("the shelf has its cards")
        .iter()
        .map(|playlist| playlist.name.clone())
        .collect();
    assert_eq!(shown, ["Mix Uk2", "Mix iP5", "Mix Opz"]);
    assert_eq!(app.home.top_mixes.get().map(Vec::len), Some(3));
    app.backend.shutdown();
}

/// Hiding songs needs the Premium playback session. A Free account's player
/// is the web player, so it is never asked; live it failed with "Hiding
/// songs needs playback on this computer" on every launch.
#[test]
fn free_never_reads_hidden_songs() {
    both("hidden-songs", |free, app| {
        app.load_hidden_songs();
        assert_eq!(app.hidden_songs_requested, !free, "free={free}");
    });
}

/// Live, 2026-10-26: a song in Next up whose lookup failed was asked for
/// again on each of the helper's state reports, 125,000 times in 30 s. A
/// failed lookup waits until the song is asked for in a new way.
#[test]
fn a_failed_next_up_lookup_is_not_repeated_on_every_report() {
    let mut app = app_for("upcoming-failed", true, SONG);
    let mut state = playing(SONG, 1);
    state.upcoming = vec!["spotify:track:b".into()];
    app.handle_local(state.clone());
    assert!(app.track_requests.contains("b"), "asked once");
    app.handle_api(ApiResponse::Track {
        id: "b".into(),
        result: Err(crate::api::ApiError::Network("no answer".into())),
    });
    for sequence in 0..50 {
        // Each report differs (position, next up rotating back), as live.
        let mut report = state.clone();
        report.position_ms = sequence * 1000;
        report.upcoming = if sequence % 2 == 0 {
            vec!["spotify:track:b".into(), "spotify:track:c".into()]
        } else {
            vec!["spotify:track:b".into()]
        };
        app.handle_local(report);
        app.handle_api(ApiResponse::Track {
            id: "c".into(),
            result: Err(crate::api::ApiError::Network("no answer".into())),
        });
    }
    assert!(
        !app.track_requests.contains("b"),
        "a failed song is not asked for again on each report"
    );
    app.backend.shutdown();
}

#[test]
fn free_next_up_comes_from_upcoming() {
    let mut app = app_for("upcoming", true, SONG);
    let mut state = playing(SONG, 1);
    state.upcoming = vec!["spotify:track:b".into(), "spotify:track:c".into()];
    app.handle_local(state);
    let uris: Vec<_> = app
        .queue
        .get()
        .expect("loaded")
        .queue
        .iter()
        .map(|item| item.uri().to_string())
        .collect();
    assert_eq!(uris, ["spotify:track:b", "spotify:track:c"]);
    app.backend.shutdown();
}

#[test]
fn radio() {
    let seed = "spotify:track:seed";
    for open_page in [true, false] {
        both("radio", |free, app| {
            let action = if open_page {
                Action::Open(Page::Radio(seed.into()))
            } else {
                Action::OpenSongRadio {
                    uri: seed.into(),
                    track: Box::new(Track {
                        uri: seed.into(),
                        ..Default::default()
                    }),
                }
            };
            let sent = run(app, action);
            if free {
                assert!(
                    matches!(sent.as_slice(), [PlayerCommand::Radio(s)] if s == seed),
                    "{sent:?}"
                );
                assert_ne!(app.page(), &Page::Radio(seed.into()));
            } else {
                assert!(
                    !sent.iter().any(|c| matches!(c, PlayerCommand::Radio(_))),
                    "{sent:?}"
                );
                assert_eq!(app.page(), &Page::Radio(seed.into()));
            }
        });
    }
}

#[test]
fn device_transfer_goes_through_the_web_player_on_free() {
    both("transfer", |free, app| {
        app.backend.take_transfer_requests();
        app.backend.take_player_commands();
        let commands = run(app, Action::Transfer("laptop".into()));
        let sent = app.backend.take_transfer_requests();
        if free {
            assert!(sent.is_empty(), "{sent:?}");
            let to = |device: Option<&str>| PlayerCommand::TransferTo(device.map(str::to_owned));
            assert_eq!(commands, [to(Some("laptop"))]);
            // Followed there, then chosen back.
            app.local.playing_on = Some(crate::player::PlayingOn {
                id: "laptop".into(),
                name: "Laptop".into(),
                kind: "computer".into(),
                volume_here: 0,
            });
            let now = app.now_playing().unwrap();
            assert_eq!(now.device_name.as_deref(), Some("Laptop"));
            let here = app.local_device_id.clone().unwrap();
            assert_eq!(run(app, Action::Transfer(here)), [to(None)]);
        } else {
            assert!(
                matches!(sent.as_slice(), [ApiRequest::Transfer { device_id, .. }] if device_id == "laptop"),
                "{sent:?}"
            );
        }
    });
}

#[test]
fn capabilities_by_plan() {
    both("caps", |free, app| {
        let caps = app.capabilities();
        for (name, value) in [
            ("receivers", caps.receivers),
            ("sound_effects", caps.sound_effects),
            ("visualizers", caps.visualizers),
            ("engine_settings", caps.engine_settings),
            ("prerelease", caps.prerelease),
        ] {
            assert_eq!(value, !free, "free={free} {name}");
        }
        for (name, value) in [
            ("devices", caps.devices),
            ("skip_next", caps.skip_next),
            ("skip_prev", caps.skip_prev),
            ("seek", caps.seek),
            ("shuffle", caps.shuffle),
            ("repeat", caps.repeat),
            ("volume", caps.volume),
            ("queue_add", caps.queue_add),
            ("radio", caps.radio),
        ] {
            assert!(value, "free={free} {name}");
        }
        assert!(caps.queue_edit, "free={free}");
    });
}

#[test]
fn ads_are_never_resumed_saved_or_recorded() {
    let mut app = app_for("ads", true, SONG);
    app.handle_local(playing(AD_URI, 2));
    app.save_session();
    assert_eq!(app.resume_track.as_deref(), Some(SONG));

    app.backend.take_player_commands();
    run(&mut app, Action::ToggleSaved(AD_URI.into()));
    let queue = std::sync::Arc::new(std::sync::Mutex::new(vec![ControlCommand::ToggleSaved]));
    app.control_commands = Some(queue);
    app.handle_control_commands();
    app.apply_actions(&egui::Context::default());
    assert!(!app.saved.contains_key(AD_URI));
    assert!(!app.saved_writes.contains_key(AD_URI));

    app.note_listening();
    assert!(app.listening.is_none());
    assert!(
        app.plays
            .plays()
            .iter()
            .all(|play| play.track.uri != AD_URI)
    );
    app.backend.shutdown();
}

#[test]
fn free_flip_to_premium_restores_premium_caps() {
    let mut app = app_for("flip", true, SONG);
    assert!(!app.capabilities().receivers);
    app.handle_playback(LocalPlayback::Unavailable);
    app.handle_playback(LocalPlayback::Ready {
        device_id: "local".into(),
    });
    let caps = app.capabilities();
    assert!(caps.receivers && caps.sound_effects && caps.engine_settings && caps.queue_edit);
    run(&mut app, Action::Transfer("phone".into()));
    assert!(!app.backend.take_transfer_requests().is_empty());
    app.backend.shutdown();
}

/// The words the settings page paints after filtering for `query`.
fn settings_text(app: &mut App, query: &str) -> String {
    let ctx = egui::Context::default();
    app.attach(&ctx);
    ctx.data_mut(|data| {
        data.insert_temp(egui::Id::unique("settings-filter"), query.to_owned());
    });
    let mut text = String::new();
    for _ in 0..2 {
        text.clear();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 2200.0),
                )),
                ..Default::default()
            },
            |ui| crate::ui::settings::show(app, ui),
        );
        output.textures_delta.clear();
        fn walk(shape: &egui::epaint::Shape, text: &mut String) {
            match shape {
                egui::epaint::Shape::Text(shape) => {
                    text.push_str(&shape.galley.job.text);
                    text.push('\n');
                }
                egui::epaint::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, text)),
                _ => {}
            }
        }
        for shape in &output.shapes {
            walk(&shape.shape, &mut text);
        }
    }
    text
}

/// Local files play through librespot, which Spotify Free's web player
/// never uses, so the folder setting is Premium's alone.
#[test]
fn local_files_setting_is_premium_only() {
    both("local-files", |free, app| {
        let text = settings_text(app, "Local files");
        assert_eq!(text.contains("Choose folder"), !free, "free={free}\n{text}");
    });
}

/// Clicking a row of Next up skips to it. On Free that is Spotify's Next,
/// once per row, so it must follow the same holds as the Next button: no
/// skips through an ad, none when Spotify holds Next, and the rows stay.
#[test]
fn free_queue_click_follows_the_next_buttons_holds() {
    let rows = ["spotify:track:b", "spotify:track:c"];
    let click = || Action::PlayFromRow {
        context: RowContext::Queue,
        uri: "spotify:track:c".into(),
        index: 1,
    };
    let queue = || {
        Loadable::Loaded(Queue {
            currently_playing: None,
            queue: rows
                .iter()
                .map(|uri| {
                    crate::api::models::PlayableItem::Track(crate::api::models::Track {
                        uri: (*uri).into(),
                        ..Default::default()
                    })
                })
                .collect(),
        })
    };
    // During an ad.
    let mut app = app_for("queue-click-ad", true, AD_URI);
    app.queue = queue();
    assert!(run(&mut app, click()).is_empty(), "no skips through an ad");
    assert_eq!(app.queue.get().map(|q| q.queue.len()), Some(2), "rows stay");
    app.backend.shutdown();
    // Spotify holding Next.
    let mut app = app_for("queue-click-held", true, SONG);
    let mut state = playing(SONG, 2);
    state.restrictions.skip_next = true;
    app.handle_local(state);
    app.backend.take_player_commands();
    app.queue = queue();
    assert!(run(&mut app, click()).is_empty(), "Next is held");
    app.backend.shutdown();
    // Allowed: one Next per row up to the chosen one.
    let mut app = app_for("queue-click-ok", true, SONG);
    app.queue = queue();
    let sent = run(&mut app, click());
    assert_eq!(
        sent.iter()
            .filter(|c| matches!(c, PlayerCommand::Next))
            .count(),
        2,
        "{sent:?}"
    );
    app.backend.shutdown();
}

/// A song queued on Free leaves the queue once Spotify plays it, so the
/// next launch does not queue it again. Spotify's state names it as the
/// playing song; the queue the app remembers must drop it then.
#[test]
fn a_free_queued_song_leaves_the_queue_once_it_plays() {
    let mut app = app_for("free-queue-consumed", true, SONG);
    run(
        &mut app,
        Action::AddToQueue {
            uri: "spotify:track:b".into(),
            label: "B".into(),
        },
    );
    assert_eq!(app.manual_queue, vec!["spotify:track:b".to_string()]);
    // Spotify plays the queued song when the current one ends.
    app.handle_local(playing("spotify:track:b", 2));
    assert!(
        app.manual_queue.is_empty(),
        "played, so no longer owed: {:?}",
        app.manual_queue
    );
    app.backend.shutdown();
}

/// Next onto a song queued on Free consumes it too.
#[test]
fn next_onto_a_free_queued_song_consumes_it() {
    let mut app = app_for("free-queue-next", true, SONG);
    run(
        &mut app,
        Action::AddToQueue {
            uri: "spotify:track:b".into(),
            label: "B".into(),
        },
    );
    run(&mut app, Action::Next);
    app.handle_local(playing("spotify:track:b", 2));
    assert!(app.manual_queue.is_empty(), "{:?}", app.manual_queue);
    app.backend.shutdown();
}

#[test]
fn free_has_no_visualizers_or_sound_effects_even_through_upstreams_helpers() {
    both("free-vis-gates", |free, app| {
        let now = app.now_playing();
        // Upstream gates visualizers and the equalizer on Soloist's routing;
        // Free's web player sound never reaches either.
        assert_eq!(app.visualizers_available(), !free);
        assert_eq!(app.audio_processing_available(), !free);
        if free {
            assert!(!app.visualizer_sounding(now.as_ref()));
        }
    });
}

#[test]
fn volume_drag_follows_the_handle() {
    both("volume-drag", |free, app| {
        let first = run(app, Action::PreviewVolume(30));
        let quick = run(app, Action::PreviewVolume(35));
        if free {
            // The helper hears the press at once, then at most one level
            // per interval, then the release.
            assert!(matches!(first.as_slice(), [PlayerCommand::Volume(_)]));
            assert!(quick.is_empty());
            app.volume_drag_sent = Some(Instant::now() - VOLUME_DRAG_INTERVAL);
            let later = run(app, Action::PreviewVolume(40));
            assert_eq!(later, vec![PlayerCommand::Volume(percent_to_volume(40))]);
        } else {
            // librespot previews every move.
            assert!(matches!(
                first.as_slice(),
                [PlayerCommand::VolumePreview(_)]
            ));
            assert!(matches!(
                quick.as_slice(),
                [PlayerCommand::VolumePreview(_)]
            ));
        }
        let released = run(app, Action::SetVolume(45));
        assert_eq!(released, vec![PlayerCommand::Volume(percent_to_volume(45))]);
        assert_eq!(app.now_playing().unwrap().volume_percent, 45);
    });
}

#[test]
fn only_premium_can_arm_a_sleep_timer() {
    both("sleep-timer", |free, app| {
        for action in [Action::SetSleepTimer(Some(60)), Action::SleepAtTrackEnd] {
            run(app, action);
            assert_eq!(app.sleep_timer.is_some(), !free);
            run(app, Action::SetSleepTimer(None));
        }
        if free {
            // A timer armed before an account switch must not pause the helper.
            app.sleep_timer = Some(SleepTimer::Deadline(Instant::now()));
            app.tick_sleep_timer(Instant::now());
            assert!(app.sleep_timer.is_none());
            assert!(app.backend.take_player_commands().is_empty());
        }
    });
}

fn discovery_history() -> crate::api::models::PlayHistory {
    use crate::api::models::{Context, PlayHistory, Track};
    PlayHistory {
        track: Track {
            uri: SONG.into(),
            ..Default::default()
        },
        context: Some(Context {
            uri: "spotify:playlist:p".into(),
            kind: "playlist".into(),
        }),
        played_at: Some("2026-01-01T12:00:00Z".into()),
    }
}

#[test]
fn search_song_uses_its_own_web_context_not_the_displayed_result_list() {
    both("discovery-search-song", |free, app| {
        let context = crate::ui::search::song_row_context(SONG);
        let sent = run(
            app,
            Action::PlayFromRow {
                context,
                uri: SONG.into(),
                index: 7,
            },
        );
        let Some(PlayerCommand::Load(spec)) = sent.last() else {
            panic!("expected load, got {sent:?}")
        };
        assert_eq!(spec.context_uri.as_deref(), Some(SONG), "free={free}");
        assert!(spec.uris.is_empty() && spec.offset_uri.is_none() && spec.offset_index.is_none());
    });
}

#[test]
fn free_home_updates_sidebar_quick_access_and_offline_snapshot() {
    use crate::api::models::{Album, CursorPage, User};
    let mut app = app_for("discovery-shared-home", true, SONG);
    app.backend.set_offline(true);
    app.user = Some(User {
        id: "example".into(),
        ..Default::default()
    });
    app.load_home(false);
    assert!(app.home.recently_played.is_loading());
    app.handle_api(ApiResponse::RecentlyPlayed {
        who: RecentsFor::Home,
        generation: app.home.generation,
        limit: HOME_RECENTS,
        result: Ok(CursorPage {
            items: vec![discovery_history()],
            ..Default::default()
        }),
    });
    assert!(
        app.recent_contexts
            .iter()
            .any(|u| u == "spotify:playlist:p")
    );
    assert_eq!(
        app.home.recently_played.get().unwrap(),
        &[discovery_history()]
    );
    let release = Album {
        uri: "spotify:album:r".into(),
        ..Default::default()
    };
    app.handle_api(ApiResponse::NewReleases {
        generation: app.home.new_releases_generation,
        result: Ok(vec![release.clone()]),
    });
    let stored = app.backend.take_home_cache_stores().pop().unwrap();
    assert_eq!(stored.account_id, "example");
    let mut restarted = app_for("discovery-shared-restart", true, SONG);
    restarted.restore_home(stored.data);
    assert_eq!(
        restarted.home.recently_played.get().unwrap(),
        &[discovery_history()]
    );
    assert_eq!(restarted.home.new_releases.get().unwrap(), &[release]);
    restarted.backend.shutdown();
    app.backend.shutdown();
}

#[test]
fn free_discovery_timeline_does_not_replace_queue_recents() {
    use crate::discovery::View;
    let mut app = app_for("discovery-panel", true, SONG);
    app.backend.set_offline(true);
    app.handle_api(ApiResponse::RecentlyPlayed {
        who: RecentsFor::Panel,
        generation: app.recents_generation,
        limit: 50,
        result: Ok(crate::api::models::CursorPage {
            items: vec![discovery_history()],
            ..Default::default()
        }),
    });
    assert!(app.recents_view.iter().any(|p| p.track.uri == SONG));
    let old = app.recents_view.clone();
    let serial = app.discovery.begin(&View::Timeline, 0).unwrap();
    app.handle_api(ApiResponse::Discovery {
        view: View::Timeline,
        serial,
        offset: 0,
        result: Ok(Default::default()),
    });
    assert_eq!(app.recents_view, old);
    app.backend.shutdown();
}

#[test]
fn free_refresh_revalidates_the_visible_discovery_sheet() {
    use crate::discovery::{FeedFilter, Kind, Sheet, View};
    let mut app = app_for("discovery-refresh", true, SONG);
    app.backend.set_offline(true);
    app.network_reachable = true;
    app.search.committed = "example".into();
    for (page, view) in [
        (Page::Home, View::Home(String::new())),
        (Page::Search, View::Search("example".into(), Kind::All)),
        (Page::NewReleases, View::Feed(FeedFilter::All)),
        (Page::Discover(View::Timeline), View::Timeline),
        (
            Page::Discover(View::Genre("g".into())),
            View::Genre("g".into()),
        ),
    ] {
        let serial = app.discovery.begin(&view, 0).unwrap();
        app.discovery.finish(
            &view,
            serial,
            0,
            Ok(Sheet {
                title: "existing".into(),
                ..Default::default()
            }),
        );
        run(&mut app, Action::Reload(page));
        assert_eq!(app.discovery.pending, Some(0));
        assert_eq!(app.discovery.visible(&view).unwrap().title, "existing");
    }
    app.backend.shutdown();
}

#[test]
fn opening_and_refreshing_whats_new_only_reads_the_active_feed() {
    use crate::discovery::{FeedFilter, View};
    both("new-release-requests", |free, app| {
        app.backend.set_offline(true);
        app.network_reachable = true;
        app.auth = AuthStatus::Connected {
            username: "demo".into(),
        };
        app.home.new_releases = Loadable::Loaded(Vec::new());
        let shelf = app.home.new_releases_generation;
        let tracks = app.home.new_release_tracks_generation;
        app.open(Page::NewReleases);
        assert_eq!(app.home.new_release_tracks_generation > tracks, !free);
        let tracks = app.home.new_release_tracks_generation;
        run(app, Action::Reload(Page::NewReleases));
        assert_eq!(app.home.new_releases_generation > shelf, !free);
        assert_eq!(app.home.new_release_tracks_generation > tracks, !free);
        assert_eq!(
            app.discovery.view,
            free.then_some(View::Feed(FeedFilter::All))
        );
    });
}

#[test]
fn premium_keeps_its_original_home_search_and_new_release_pages() {
    use crate::discovery::{FeedFilter, Kind, View};
    both("discovery-route-renderers", |free, app| {
        app.backend.set_offline(true);
        app.network_reachable = true;
        app.run_search("example".into());
        assert_eq!(app.search.catalogue_pending, !free);
        for (page, view) in [
            (Page::Home, View::Home(String::new())),
            (Page::Search, View::Search("example".into(), Kind::All)),
            (Page::NewReleases, View::Feed(FeedFilter::All)),
        ] {
            app.actions.clear();
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(Default::default(), |ui| match page {
                Page::Home => crate::ui::home::show(app, ui),
                Page::Search => crate::ui::search::show(app, ui),
                Page::NewReleases => crate::ui::new_releases::page(app, ui),
                _ => unreachable!(),
            });
            output.textures_delta.clear();
            assert_eq!(
                app.actions
                    .iter()
                    .any(|a| matches!(a,Action::ReadDiscovery(v,0) if *v == view)),
                free,
                "{page:?}"
            );
        }
        app.run_search(String::new());
        assert_eq!(
            app.discovery_page(&Page::Search),
            free.then_some(View::Browse)
        );
    });
}

#[test]
fn discovery_refresh_shortcuts_target_the_current_page_only_on_free() {
    both("discovery-refresh-keys", |free, app| {
        app.backend.set_offline(true);
        app.open(Page::Home);
        for (key, modifiers) in [
            (
                egui::Key::R,
                egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND,
            ),
            (egui::Key::F5, egui::Modifiers::NONE),
        ] {
            app.actions.clear();
            let key = egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            };
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![key],
                    ..Default::default()
                },
                |ui| crate::ui::show(app, ui),
            );
            output.textures_delta.clear();
            assert_eq!(
                app.actions
                    .iter()
                    .any(|a| matches!(a, Action::Reload(Page::Home))),
                free
            );
        }
    });
}

fn discovery_test_home(app: &mut App, shelf_count: usize) -> crate::discovery::View {
    use crate::discovery::{Card, Section, Sheet, View};
    let view = View::Home(String::new());
    let card = Card {
        uri: "spotify:album:example".into(),
        title: "Example".into(),
        subtitle: String::new(),
        image: None,
        tile_color: None,
        history: None,
        kind: "Album".into(),
        item: None,
    };
    let sheet = Sheet {
        sections: (0..shelf_count)
            .map(|n| Section {
                title: format!("Shelf {n}"),
                cards: vec![card.clone()],
                more: None,
            })
            .collect(),
        ..Default::default()
    };
    let serial = app.discovery.begin(&view, 0).unwrap();
    app.discovery.finish(&view, serial, 0, Ok(sheet));
    view
}

#[test]
fn free_home_back_keeps_its_scroll_before_the_background_answer() {
    use crate::api::models::User;
    let mut app = app_for("discovery-back-scroll", true, SONG);
    app.backend.set_offline(true);
    app.auth = AuthStatus::Connected {
        username: "first".into(),
    };
    app.user = Some(User {
        id: "first".into(),
        ..Default::default()
    });
    app.open(Page::Home);
    let view = discovery_test_home(&mut app, 20);
    let ctx = egui::Context::default();
    let draw = |app: &mut App| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 600.),
                )),
                ..Default::default()
            },
            |ui| crate::ui::show(app, ui),
        );
        output.textures_delta.clear();
    };
    draw(&mut app);
    app.restore_scroll = Some((Page::Home.encode(), 420.));
    draw(&mut app);
    let previous = app.page_scroll.as_ref().unwrap().1;
    assert!(previous > 300.);
    app.open(Page::Album("example".into()));
    draw(&mut app);
    run(&mut app, Action::Back);
    assert_eq!(app.page(), &Page::Home);
    draw(&mut app);
    assert!((app.page_scroll.as_ref().unwrap().1 - previous).abs() < 2.);
    assert!(
        app.actions
            .iter()
            .any(|a| matches!(a,Action::ReadDiscovery(v,0) if v==&view))
    );
    app.handle_api(ApiResponse::Me(Ok(User {
        id: "second".into(),
        ..Default::default()
    })));
    assert!(app.discovery.visible(&view).is_none());
    app.backend.shutdown();
}

#[test]
fn free_discovery_cover_toggles_its_playing_context_instead_of_restarting() {
    let mut app = app_for("discovery-cover", true, SONG);
    app.backend.set_offline(true);
    let _ = discovery_test_home(&mut app, 1);
    app.assumed_context = Some(AssumedContext {
        uri: "spotify:album:example".into(),
        shuffle: None,
        at: Instant::now(),
    });
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let frame = |app: &mut App, events| {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 600.),
                )),
                events,
                ..Default::default()
            },
            |ui| crate::ui::home::show(app, ui),
        );
        output.textures_delta.clear();
        output.platform_output.accesskit_update.unwrap()
    };
    let tree = frame(&mut app, vec![]);
    let rect = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Example, "))
        .unwrap()
        .1
        .bounds()
        .unwrap();
    let hover = egui::pos2(rect.x0 as f32 + 25., rect.y0 as f32 + 25.);
    let tree = frame(&mut app, vec![egui::Event::PointerMoved(hover)]);
    let target = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some("Pause"))
        .expect("playing album offers Pause")
        .0;
    frame(
        &mut app,
        vec![egui::Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node: target,
                action: egui::accesskit::Action::Click,
                data: None,
            },
        )],
    );
    assert!(app.actions.iter().any(|a| matches!(a, Action::TogglePlay)));
    assert!(
        !app.actions
            .iter()
            .any(|a| matches!(a, Action::PlayContext { .. }))
    );
    app.assumed_context = None;
    let tree = frame(&mut app, vec![egui::Event::PointerMoved(hover)]);
    assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some("Play")));
    app.backend.shutdown();
}

#[test]
fn playlist_copy_preserves_order_and_uses_the_duplicate_prompt_only_on_free() {
    for free in [false, true] {
        let mut app = app_for("playlist-copy", free, SONG);
        crate::demo::populate(&mut app);
        if free {
            app.local_device_id = Some(DEVICE_ID.into());
        }
        let selection: Vec<_> = app.playlist_pages["pl1"]
            .items
            .items
            .iter()
            .take(2)
            .filter_map(PlaylistItem::playable)
            .cloned()
            .collect();
        let ordered = vec![
            selection[1].clone(),
            selection[0].clone(),
            selection[1].clone(),
        ];
        app.playlist_pages.insert(
            "source".into(),
            PlaylistPage {
                playlist: Loadable::Loaded(Playlist {
                    id: "source".into(),
                    name: "Source".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        let ctx = egui::Context::default();
        app.apply(
            Action::CopyPlaylist {
                id: "source".into(),
                destination: None,
            },
            &ctx,
        );
        let pending = app.playlist_pages["source"]
            .copy_pending
            .as_ref()
            .map(|p| p.0);
        assert_eq!(pending.is_some(), free);
        if let Some(generation) = pending {
            let reply = |generation| ApiResponse::CopyPlaylist {
                id: "source".into(),
                generation,
                result: Ok(ordered.clone()),
            };
            app.handle_api(reply(generation + 1));
            assert!(app.dialog.is_none());
            app.handle_api(reply(generation));
            let Some(Dialog::CreatePlaylist {
                name,
                add_uris,
                public,
            }) = app.dialog.take()
            else {
                panic!()
            };
            assert!(!public);
            assert_eq!(name, "Source");
            assert_eq!(
                add_uris,
                ordered.iter().map(PlayableItem::uri).collect::<Vec<_>>()
            );
            app.apply(
                Action::CopyPlaylist {
                    id: "source".into(),
                    destination: Some("pl1".into()),
                },
                &ctx,
            );
            app.handle_api(reply(
                app.playlist_pages["source"]
                    .copy_pending
                    .as_ref()
                    .unwrap()
                    .0,
            ));
            assert!(
                matches!(&app.dialog,Some(Dialog::ConfirmPlaylistDuplicates{items,..}) if items.iter().map(PlayableItem::uri).eq(ordered.iter().map(PlayableItem::uri)))
            );
        }
        app.backend.shutdown();
    }
}
