use std::time::Duration;

pub struct Translation {
    pub text: String,
}

pub trait TranslationBackend {
    async fn translate(&self, source: &str, target_language: &str) -> Translation;
}

pub struct PreviewBackend;

impl TranslationBackend for PreviewBackend {
    async fn translate(&self, source: &str, target_language: &str) -> Translation {
        // Give the demo a shorter delay so it can overtake a pending translation.
        let (text, delay_ms) = match (source, target_language) {
            ("The window follows the active screen.", "es") => {
                ("La ventana sigue a la pantalla activa.".to_owned(), 150)
            }
            _ => (format!("Simulated translation\n\n{source}"), 400),
        };
        futures_timer::Delay::new(Duration::from_millis(delay_ms)).await;
        Translation { text }
    }
}
