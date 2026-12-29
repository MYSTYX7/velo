//! The video in the fullscreen viewer: one large player, and what its
//! controls do.
//!
//! Playing, pausing and fetching are [`WhatsAppApp::toggle_video`]'s, which a
//! status update uses too. What is here follows from the viewer: a video
//! plays because the viewer reached it and is put away once it moved on,
//! however it moved on.

use std::time::Duration;

use gpui::{
    AnyView, AppContext as _, Context, Entity, Pixels, Point, RenderImage, Task, WeakEntity,
};
use velo_audio::AudioPlayer;
use velo_core::{ChatMessage, DownloadableMedia, MediaType};
use wacore::time::Instant;

use super::transfer_meter::Meter;
use super::{AudioHolder, WhatsAppApp};
use crate::retained_image::RetainedImage;
use crate::video::VideoPlayerState;

/// How long the controls stay once the pointer rests.
const CONTROLS_STAY: Duration = Duration::from_millis(2500);
/// How far the arrow keys go.
const SEEK_STEP: f32 = 5.0;
/// How often a paused player asks for the picture of a position it was sent
/// to, and for how long at most: one that will not decode never arrives.
const SETTLE_POLL: Duration = Duration::from_millis(15);
const SETTLE_LIMIT: Duration = Duration::from_secs(5);

/// A bar the pointer can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayerBar {
    Position,
    Volume,
}

pub(super) struct ViewerVideo {
    /// The message whose video the viewer is showing.
    showing: Option<String>,
    /// Its thumbnail, held because the file takes its place in the message
    /// before there is a frame to draw.
    poster: Option<RetainedImage>,
    pub(super) meter: Option<Entity<Meter>>,
    /// Kept from one video to the next, until Velo is closed.
    volume: f32,
    muted: bool,
    /// The bar being held, and whether the video played when it was taken.
    held: Option<(PlayerBar, bool)>,
    pointer: Option<Point<Pixels>>,
    moved: Option<Instant>,
    over_controls: bool,
    asleep: bool,
    idle: Option<Task<()>>,
    settle: Option<Task<()>>,
    /// The video whose sound is being made ready, and that work.
    sound: Option<(String, Task<()>)>,
}

impl Default for ViewerVideo {
    fn default() -> Self {
        Self {
            showing: None,
            poster: None,
            meter: None,
            volume: 1.0,
            muted: false,
            held: None,
            pointer: None,
            moved: None,
            over_controls: false,
            asleep: false,
            idle: None,
            settle: None,
            sound: None,
        }
    }
}

/// What the viewer draws of its video.
pub struct ViewerVideoProps {
    pub state: VideoPlayerState,
    pub frame: Option<std::sync::Arc<RenderImage>>,
    pub poster: Option<RetainedImage>,
    /// How far the download is, while there is one.
    pub progress: Option<AnyView>,
    pub position: Duration,
    /// Unknown until the file is here.
    pub duration: Option<Duration>,
    /// A GIF: silent, over and over, nothing to control.
    pub looping: bool,
    pub muted: bool,
    pub volume: f32,
    pub controls: bool,
}

fn is_video(message: &ChatMessage) -> bool {
    message
        .media
        .as_ref()
        .is_some_and(|media| media.media_type == MediaType::Video)
}

impl WhatsAppApp {
    /// Play what the viewer has come to and put away what it left.
    ///
    /// Called where the viewer moves, so a browser still counts the click,
    /// and from an observer of the viewer: a revoke, another conversation or
    /// a sign-out close it without passing through here.
    pub(super) fn sync_viewer_video(&mut self, cx: &mut Context<Self>) {
        let message = self
            .media_viewer_message(cx)
            .filter(|message| is_video(message));
        if message.map(|message| &message.id) == self.viewer_video.showing.as_ref() {
            return;
        }
        let next = message.cloned();
        if let Some(left) = self.viewer_video.showing.take() {
            self.put_video_away(&left);
            self.sweep_retained_media(cx);
        }
        let Some((message, media)) = next.and_then(|message| {
            let media = message.media.clone()?;
            Some((message, media))
        }) else {
            return;
        };
        self.viewer_video = ViewerVideo {
            showing: Some(message.id.clone()),
            poster: (media.data_is_preview && !media.data.is_empty())
                .then(|| self.get_decoded_image(&message.id, &media, cx))
                .flatten(),
            volume: self.viewer_video.volume,
            muted: self.viewer_video.muted,
            ..ViewerVideo::default()
        };
        self.apply_viewer_volume();
        self.toggle_video(message.id, media.downloadable, cx);
        self.keep_controls(cx);
    }

    /// Stop a video and let go of everything but its poster.
    fn put_video_away(&mut self, id: &str) {
        if self.active_media.message_id() == Some(id) || self.audio.message_id() == Some(id) {
            self.stop_hidden_media();
        }
        if self.pending_media_request.as_deref() == Some(id) {
            self.pending_media_request = None;
        }
        if self
            .video_players
            .get_mut(id)
            .is_some_and(|player| !player.rest())
        {
            self.video_players.remove(id);
        }
        // A status update has no control that could turn it up again.
        self.audio_player.set_track_volume(1.0);
    }

    pub fn viewer_video_props(&self) -> Option<ViewerVideoProps> {
        let video = &self.viewer_video;
        let id = video.showing.as_deref()?;
        let player = self.video_players.get(id);
        // Without a player the attempt ended before it began: no connection,
        // or a browser that cannot decode.
        let state = player.map_or(VideoPlayerState::Error, |player| player.state());
        Some(ViewerVideoProps {
            state,
            frame: player.and_then(|player| player.current_frame()),
            poster: video.poster.clone(),
            progress: video
                .meter
                .clone()
                .filter(|_| state == VideoPlayerState::Downloading)
                .map(Into::into),
            position: player.map_or(Duration::ZERO, |player| player.current_time()),
            duration: player.and_then(|player| player.duration()),
            looping: player.is_some_and(|player| player.is_looping()),
            muted: video.muted || video.volume <= 0.0,
            volume: video.volume,
            controls: !video.asleep || !state.is_playing(),
        })
    }

    fn viewer_download(&self, id: &str) -> Option<DownloadableMedia> {
        self.video_media(id)?.downloadable.clone()
    }

    /// Play, pause, or try again after an error.
    pub fn toggle_viewer_video(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.viewer_video.showing.clone() else {
            return;
        };
        self.keep_controls(cx);
        let downloadable = self.viewer_download(&id);
        self.toggle_video(id, downloadable, cx);
    }

    /// Five seconds back or on.
    pub fn step_viewer_video(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(id) = self.viewer_video.showing.clone() else {
            return;
        };
        let Some(player) = self
            .video_players
            .get(&id)
            .filter(|player| !player.is_looping())
        else {
            return;
        };
        let at = player.current_time().as_secs_f32();
        let to = at + if forward { SEEK_STEP } else { -SEEK_STEP };
        self.keep_controls(cx);
        self.seek_video(&id, Duration::from_secs_f32(to.max(0.0)), cx);
    }

    fn seek_video(&mut self, id: &str, to: Duration, cx: &mut Context<Self>) {
        let Some(player) = self.video_players.get_mut(id) else {
            return;
        };
        player.seek(to);
        let playing = player.state().is_playing();
        if self.audio.message_id() == Some(id) {
            let total = self.audio_player.total_secs();
            // Refused where the sound had already run out.
            if total <= 0.0 || !self.audio_player.seek(to.as_secs_f32() / total) {
                self.audio_player.stop();
                self.audio = AudioHolder::None;
            }
        }
        if playing && self.audio.message_id() != Some(id) {
            self.start_video_sound(id, cx);
        }
        if !playing {
            self.settle_viewer_video(id.to_owned(), cx);
        }
        cx.notify();
    }

    /// Play a video's sound from where its picture is.
    ///
    /// At once where the track is ready, as it is the first time. Otherwise
    /// it is made ready in the background, and joins the picture where that
    /// has got to by then.
    pub(super) fn start_video_sound(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(player) = self.video_players.get_mut(id) else {
            return;
        };
        if let Some(track) = player.take_track() {
            self.play_video_track(id, track);
            return;
        }
        let Some(audio) = player.get_audio().cloned() else {
            return;
        };
        let length = audio.samples.len() as f32 / audio.sample_rate.max(1) as f32;
        if player.current_time().as_secs_f32() >= length
            || matches!(&self.viewer_video.sound, Some((pending, _)) if pending == id)
        {
            return;
        }
        let preparation = cx.background_spawn(async move {
            AudioPlayer::prepare_track(&audio.samples, audio.sample_rate)
        });
        let owner = id.to_owned();
        let task = cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let prepared = preparation.await;
            let _ = entity.update(cx, |app, _| {
                let id = match app.viewer_video.sound.take() {
                    Some((id, task)) => {
                        // This very task, which is about to end by itself.
                        task.detach();
                        id
                    }
                    None => return,
                };
                match prepared {
                    Ok(track) if app.active_media.is_playing(&id) => {
                        app.play_video_track(&id, track);
                    }
                    Ok(_) => {}
                    Err(error) => log::warn!("Failed to prepare video audio: {error}"),
                }
            });
        });
        self.viewer_video.sound = Some((owner, task));
    }

    fn play_video_track(&mut self, id: &str, track: velo_audio::PreparedTrack) {
        let Some(at) = self
            .video_players
            .get(id)
            .filter(|player| player.state().is_playing())
            .map(|player| player.current_time())
        else {
            return;
        };
        if let Err(error) = self.audio_player.play_track(track, at.as_secs_f32()) {
            log::warn!("Failed to play video audio: {error}");
            return;
        }
        // Ownership only on success: recording it for a dead sink would turn
        // every later resume into a silent no-op.
        self.audio = AudioHolder::VideoTrack {
            message_id: id.to_owned(),
        };
        // Opening the speaker takes a moment, which the picture waits for.
        if let Some(player) = self.video_players.get_mut(id) {
            player.seek(at);
        }
    }

    /// Repaint until the picture of a paused position has arrived.
    fn settle_viewer_video(&mut self, id: String, cx: &mut Context<Self>) {
        self.viewer_video.settle = Some(cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let start = Instant::now();
            while start.elapsed() < SETTLE_LIMIT {
                crate::platform::sleep(SETTLE_POLL).await;
                let waiting = entity.update(cx, |app, cx| {
                    let Some(player) = app.video_players.get_mut(&id) else {
                        return false;
                    };
                    if !player.awaits_frame() {
                        return false;
                    }
                    if player.poll_paused() || player.state().is_error() {
                        cx.notify();
                    }
                    player.awaits_frame()
                });
                if !waiting.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    fn apply_viewer_volume(&mut self) {
        let video = &self.viewer_video;
        let volume = match (&video.showing, video.muted) {
            (None, _) => 1.0,
            (Some(_), true) => 0.0,
            // Squared, because loudness is heard that way: half the bar
            // sounds about half as loud.
            (Some(_), false) => video.volume * video.volume,
        };
        self.audio_player.set_track_volume(volume);
    }

    pub fn toggle_viewer_mute(&mut self, cx: &mut Context<Self>) {
        let video = &mut self.viewer_video;
        if video.volume <= 0.0 {
            // Turned all the way down, so there is nothing to come back to.
            video.volume = 1.0;
            video.muted = false;
        } else {
            video.muted = !video.muted;
        }
        self.apply_viewer_volume();
        self.keep_controls(cx);
        cx.notify();
    }

    pub fn holds_player_bar(&self, bar: PlayerBar) -> bool {
        self.viewer_video.held.is_some_and(|(held, _)| held == bar)
    }

    /// The pointer went down on a bar. A video held by its position waits,
    /// and plays on from where it is let go.
    pub fn hold_player_bar(&mut self, bar: PlayerBar, part: f32, cx: &mut Context<Self>) {
        let Some(id) = self.viewer_video.showing.clone() else {
            return;
        };
        let playing = bar == PlayerBar::Position
            && self
                .video_players
                .get(&id)
                .is_some_and(|player| player.state().is_playing());
        if playing {
            self.toggle_video(id, None, cx);
        }
        self.viewer_video.held = Some((bar, playing));
        self.move_player_bar(part, cx);
    }

    pub fn move_player_bar(&mut self, part: f32, cx: &mut Context<Self>) {
        let part = part.clamp(0.0, 1.0);
        match self.viewer_video.held {
            Some((PlayerBar::Volume, _)) => {
                self.viewer_video.volume = part;
                self.viewer_video.muted = false;
                self.apply_viewer_volume();
                cx.notify();
            }
            Some((PlayerBar::Position, _)) => {
                let Some(id) = self.viewer_video.showing.clone() else {
                    return;
                };
                if let Some(total) = self.video_players.get(&id).and_then(|p| p.duration()) {
                    self.seek_video(&id, total.mul_f32(part), cx);
                }
            }
            None => {}
        }
    }

    pub fn release_player_bar(&mut self, cx: &mut Context<Self>) {
        let Some((_, played)) = self.viewer_video.held.take() else {
            return;
        };
        if played && let Some(id) = self.viewer_video.showing.clone() {
            self.toggle_video(id, None, cx);
        }
        self.keep_controls(cx);
        cx.notify();
    }

    /// The pointer moved over the viewer.
    pub fn viewer_pointer_moved(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        // A repaint under a resting pointer reports it again where it was.
        if self.viewer_video.showing.is_some() && self.viewer_video.pointer.replace(at) != Some(at)
        {
            self.keep_controls(cx);
        }
    }

    pub fn viewer_controls_hovered(&mut self, over: bool, cx: &mut Context<Self>) {
        self.viewer_video.over_controls = over;
        self.keep_controls(cx);
    }

    /// Show the controls, and hide them again once the pointer has rested.
    fn keep_controls(&mut self, cx: &mut Context<Self>) {
        let video = &mut self.viewer_video;
        video.moved = Some(Instant::now());
        if std::mem::take(&mut video.asleep) {
            cx.notify();
        }
        if video.idle.is_some() {
            return;
        }
        video.idle = Some(cx.spawn(async move |entity: WeakEntity<Self>, cx| {
            let mut wait = CONTROLS_STAY;
            loop {
                crate::platform::sleep(wait).await;
                let left = entity.update(cx, |app, cx| {
                    let video = &mut app.viewer_video;
                    if video.over_controls || video.held.is_some() {
                        return Some(CONTROLS_STAY);
                    }
                    let rested = video.moved.map_or(CONTROLS_STAY, |at| at.elapsed());
                    if rested < CONTROLS_STAY {
                        return Some(CONTROLS_STAY - rested);
                    }
                    video.asleep = true;
                    video.idle = None;
                    cx.notify();
                    None
                });
                match left {
                    Ok(Some(left)) => wait = left,
                    _ => break,
                }
            }
        }));
    }

    /// Hold the viewer's video a third of the way through its download.
    #[cfg(all(test, not(target_family = "wasm")))]
    pub(super) fn review_video_loading(&mut self, id: &str, cx: &mut Context<Self>) {
        const LENGTH: u64 = 18_400_000;
        let (meter, progress) = Meter::subscribe(LENGTH, cx);
        self.viewer_video.meter = Some(meter);
        self.video_players
            .entry(id.to_owned())
            .or_default()
            .set_downloading();
        cx.spawn(async move |_, _| {
            crate::platform::sleep(Duration::from_secs(1)).await;
            let _ = progress.send((0, LENGTH / 3));
            // Alive as a transfer's is, or the meter would call it over.
            crate::platform::sleep(Duration::from_secs(600)).await;
            drop(progress);
        })
        .detach();
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use std::sync::Arc;

    use gpui::{TestAppContext, point, px};
    use velo_core::{Chat, MediaContent};

    use super::*;

    const CHAT: &str = "album@example.invalid";

    fn clip(data: Vec<u8>, gif: bool) -> MediaContent {
        let mut media = MediaContent::video(Arc::new(data), Some(1));
        media.data_is_preview = false;
        media.is_animated = gif;
        media
    }

    /// A photo, a video, a GIF and a file that is no video, in one chat.
    fn album(cx: &mut TestAppContext) -> Entity<WhatsAppApp> {
        cx.update(|cx| {
            gpui_component::init(cx);
            crate::theme::init(cx);
        });
        let app = cx.update(|cx| cx.new(WhatsAppApp::new));
        app.update(cx, |app, _| {
            let mut chat = Chat::new(CHAT.into());
            let photo = MediaContent::image(Arc::new(vec![1]), "image/jpeg".into(), false);
            // Long enough that no slow test machine sees its end.
            let video = || crate::video::synthetic_clip(2000);
            for (id, media) in [
                ("photo", photo),
                ("video", clip(video(), false)),
                ("gif", clip(video(), true)),
                ("broken", clip(vec![7; 64], false)),
            ] {
                let mut message = velo_core::fixtures::message(id, CHAT, "");
                message.media = Some(media);
                chat.messages.push(message);
            }
            app.chats.push(Arc::new(chat));
            app.selected_chat = Some(CHAT.into());
        });
        app
    }

    fn state(app: &Entity<WhatsAppApp>, id: &str, cx: &mut TestAppContext) -> VideoPlayerState {
        app.read_with(cx, |app, _| {
            app.video_player_state(id).unwrap_or(VideoPlayerState::Idle)
        })
    }

    /// Give decoding and its timers real time until `id` is in `wanted`.
    fn reach(
        app: &Entity<WhatsAppApp>,
        id: &str,
        wanted: VideoPlayerState,
        cx: &mut TestAppContext,
    ) {
        for _ in 0..500 {
            cx.run_until_parked();
            if state(app, id, cx) == wanted {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("{id} stayed {:?}", state(app, id, cx));
    }

    #[gpui::test]
    fn a_video_plays_as_it_opens_and_is_put_away_as_it_is_left(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let app = album(cx);
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_media_viewer("video", window, cx);
            });
        });
        reach(&app, "video", VideoPlayerState::Playing, cx);
        app.update(cx, |app, cx| {
            let video = app.viewer_video_props().expect("a video is shown");
            assert!(video.frame.is_some() && !video.looping);
            assert!(video.duration.is_some_and(|total| total > Duration::ZERO));
            app.step_media_viewer(true, cx);
        });
        // A GIF next: one player at a time, and what was left keeps a poster.
        reach(&app, "gif", VideoPlayerState::Playing, cx);
        app.update(cx, |app, cx| {
            assert_eq!(
                app.video_player_state("video"),
                Some(VideoPlayerState::Idle)
            );
            assert!(app.video_poster("video").is_some());
            assert!(app.video_players["video"].duration().is_none());
            assert!(app.viewer_video_props().unwrap().looping);
            // The viewer closing by itself, as it does for a deleted message.
            app.viewer.update(cx, |viewer, cx| viewer.close(cx));
        });
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.viewer_video_props().is_none());
            assert_eq!(app.video_player_state("gif"), Some(VideoPlayerState::Idle));
            assert!(app.active_media.message_id().is_none());
        });
    }

    #[gpui::test]
    fn leaving_while_it_loads_never_starts_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let app = album(cx);
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_media_viewer("video", window, cx);
                app.close_media_viewer(cx);
            });
        });
        for _ in 0..40 {
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
        app.read_with(cx, |app, _| {
            assert!(app.video_player_state("video").is_none());
            assert!(app.active_media.message_id().is_none());
        });
    }

    #[gpui::test]
    fn a_file_that_will_not_play_says_so_and_can_be_tried_again(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let app = album(cx);
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_media_viewer("broken", window, cx);
            });
        });
        reach(&app, "broken", VideoPlayerState::Error, cx);
        app.update(cx, |app, cx| {
            app.toggle_viewer_video(cx);
            assert!(app.video_player_state("broken").unwrap().is_loading());
        });
        reach(&app, "broken", VideoPlayerState::Error, cx);
    }

    #[gpui::test]
    fn a_held_bar_waits_and_plays_on(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let app = album(cx);
        let (_, cx) = cx.add_window_view(|_, _| gpui::Empty);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_media_viewer("video", window, cx);
            });
        });
        reach(&app, "video", VideoPlayerState::Playing, cx);
        app.update(cx, |app, cx| {
            app.hold_player_bar(PlayerBar::Position, 0.5, cx);
            let video = app.viewer_video_props().unwrap();
            assert_eq!(video.state, VideoPlayerState::Paused);
            assert_eq!(video.position, video.duration.unwrap() / 2);
            app.release_player_bar(cx);
            assert!(app.viewer_video_props().unwrap().state.is_playing());

            // Sound off is not the same as turned down, and comes back.
            app.hold_player_bar(PlayerBar::Volume, 0.4, cx);
            app.release_player_bar(cx);
            app.toggle_viewer_mute(cx);
            assert!(app.viewer_video_props().unwrap().muted);
            app.toggle_viewer_mute(cx);
            let video = app.viewer_video_props().unwrap();
            assert!(!video.muted && video.volume == 0.4);

            // A pointer reported where it already was does not wake them.
            app.viewer_pointer_moved(point(px(1.), px(1.)), cx);
            app.viewer_video.asleep = true;
            app.viewer_pointer_moved(point(px(1.), px(1.)), cx);
            assert!(app.viewer_video.asleep);
            app.viewer_pointer_moved(point(px(2.), px(1.)), cx);
            assert!(!app.viewer_video.asleep);
        });
    }
}
