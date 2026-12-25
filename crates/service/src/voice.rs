//! Optional voice clipping ("clip that"), off by default.
//!
//! Uses the offline Windows speech recognizer with a tiny phrase-list grammar, so it only
//! listens for the configured phrase and no audio leaves the PC. The recognizer exists only
//! while the setting is enabled.

use crate::app::{App, Cmd};
use std::sync::Arc;
use windows::core::HSTRING;
use windows::Foundation::TypedEventHandler;
use windows::Media::SpeechRecognition::*;

pub struct VoiceClipper {
    recognizer: SpeechRecognizer,
    token: i64,
}

unsafe impl Send for VoiceClipper {}

impl Drop for VoiceClipper {
    fn drop(&mut self) {
        // Windows sometimes never finishes ending a session, which used to freeze the recorder
        // while it quit. So it is ended on its own thread and only waited for briefly.
        let (recognizer, token) = (self.recognizer.clone(), self.token);
        let (done, ended) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            if let Ok(session) = recognizer.ContinuousRecognitionSession() {
                let _ = session.RemoveResultGenerated(token);
                if let Ok(op) = session.CancelAsync() {
                    let _ = op.join();
                }
            }
            let _ = recognizer.Close();
            let _ = done.send(());
        });
        if ended.recv_timeout(std::time::Duration::from_secs(2)).is_err() {
            log::warn!("voice clipping took too long to stop");
        }
    }
}

fn start(app: &Arc<App>) -> anyhow::Result<VoiceClipper> {
    let phrase = app.settings.read().voice_phrase.trim().to_lowercase();
    let mut phrases = vec![HSTRING::from("clip that")];
    if !phrase.is_empty() && phrase != "clip that" {
        phrases.push(HSTRING::from(phrase.as_str()));
    }
    let recognizer = SpeechRecognizer::new()?;
    let list = windows_collections::IIterable::<HSTRING>::from(phrases);
    let constraint = SpeechRecognitionListConstraint::Create(&list)?;
    recognizer.Constraints()?.Append(&constraint)?;
    let compiled = recognizer.CompileConstraintsAsync()?.join()?;
    if compiled.Status()? != SpeechRecognitionResultStatus::Success {
        anyhow::bail!("speech grammar could not be compiled ({:?})", compiled.Status()?);
    }
    let session = recognizer.ContinuousRecognitionSession()?;
    let a = app.clone();
    let token = session.ResultGenerated(&TypedEventHandler::<SpeechContinuousRecognitionSession, SpeechContinuousRecognitionResultGeneratedEventArgs>::new(move |_, args| {
        if let Some(args) = args.as_ref() {
            let result = args.Result()?;
            let conf = result.Confidence()?;
            if conf == SpeechRecognitionConfidence::High || conf == SpeechRecognitionConfidence::Medium {
                log::info!("voice clip: \"{}\"", result.Text()?);
                a.send(Cmd::SaveReplay(None));
            }
        }
        Ok(())
    }))?;
    session.StartAsync()?.join()?;
    log::info!("voice clipping enabled");
    Ok(VoiceClipper { recognizer, token })
}

/// Starts or stops the recognizer to match the setting.
pub fn sync(app: &Arc<App>) {
    let want = app.settings.read().voice_clip;
    let mut v = app.voice.lock();
    match (want, v.is_some()) {
        (true, false) => match start(app) {
            Ok(c) => *v = Some(c),
            Err(e) => {
                log::warn!("voice clipping unavailable: {e:#}");
                drop(v);
                crate::notify::error(app, "Voice clipping is unavailable (check Windows speech and microphone privacy settings)");
            }
        },
        (false, true) => *v = None,
        _ => {}
    }
}
