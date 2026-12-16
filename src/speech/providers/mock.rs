//! Silent playback shared by the two debug providers.
use crate::speech::{Playback, SpeechBackend, SpeechCompletion, SpeechRequest};
use gpui_kit::{BackgroundExecutor, Task};
use std::time::Duration;

pub(super) struct MockBackend(pub(super) BackgroundExecutor);

impl SpeechBackend for MockBackend {
    fn speak(&mut self, request: SpeechRequest, completion: SpeechCompletion) -> Box<dyn Playback> {
        let duration =
            Duration::from_millis(1500 + 60 * request.text.chars().take(50).count() as u64);
        let timer = self.0.timer(duration);
        Box::new(MockPlayback(self.0.spawn(async move {
            timer.await;
            completion(Ok(()));
        })))
    }
}

struct MockPlayback(Task<()>);

impl Playback for MockPlayback {
    fn stop(self: Box<Self>) {
        drop(self.0);
    }
}
