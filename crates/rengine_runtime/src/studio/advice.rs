//! One question to the connected account about a text that the author has read before. Nothing
//! else goes along: no history, no scene and no tools. The answer is plain text.
use super::*;
use provider::{chat, profiles::Report};

/// A question on its way. Dropping it stops the work.
pub(crate) struct Question {
    answer: oneshot::Receiver<std::result::Result<String, provider::Error>>,
    task: JoinHandle<()>,
}

impl Question {
    /// The answer or the reason in English, once.
    pub(crate) fn answer(&mut self) -> Option<std::result::Result<String, String>> {
        match self.answer.try_recv() {
            Ok(answer) => Some(answer.map_err(|error| error.to_string())),
            Err(oneshot::error::TryRecvError::Empty) => None,
            Err(oneshot::error::TryRecvError::Closed) => Some(Err(Failure::Worker.to_string())),
        }
    }
}

impl Drop for Question {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Studio {
    /// Send exactly this text once to the selected account.
    pub(crate) fn ask_about(&self, text: String) -> std::result::Result<Question, String> {
        self.send_text(text).map_err(|error| error.to_string())
    }

    fn send_text(&self, text: String) -> Result<Question> {
        let runtime = self.runtime.as_ref().ok_or(Failure::Worker)?;
        let profile = self.view.accounts.selected().cloned();
        let (provider, model) = match &profile {
            Some(row) => (row.provider, row.model.clone()),
            None => self
                .view
                .active
                .clone()
                .ok_or(provider::Error::Disconnected)?,
        };
        let context = chat::Context {
            limit: self.view.preferences.limit(provider, &model),
            reply: self.view.settings.project.reply,
            text_only: true,
            ..chat::Context::default()
        };
        #[cfg(test)]
        let fixture = self.accounts.fixture.clone();
        let (sender, answer) = oneshot::channel();
        let task = runtime.spawn(async move {
            #[cfg(test)]
            if let (Some(fixture), Some(row)) = (fixture, &profile) {
                let sent = fixture.send((row.id, text));
                let sent = sent.map_err(|_| provider::Error::Request);
                let _ = sender.send(sent.map(|()| "Fixture answer".into()));
                return;
            }
            let scene = ProjectSnapshot::default();
            let result = match profile {
                Some(row) => {
                    let mut report = Report::default();
                    row.send(&text, &scene, &context, |_| {}, &mut report).await
                }
                None => chat::send(provider, model, &text, &scene, &context, |_| {}).await,
            };
            let _ = sender.send(result.map(|answer| answer.text));
        });
        Ok(Question { answer, task })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use provider::profiles::Profile;
    use rengine_ui::{
        Panels,
        export::{Advice, Command, Consent, Failure as Refusal, receiver},
    };
    use std::sync::mpsc;

    type Test<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

    /// An editor with one account. Its requests end in the channel, not in the network.
    fn editor() -> Test<(EditorSession, mpsc::Receiver<(Uuid, String)>)> {
        let mut e = EditorSession::starter()?;
        let row = Profile::new("Stüdyo".into(), Provider::OpenAi, "gpt-model".into());
        e.studio.view.accounts.active = Some(row.id);
        e.studio.view.accounts.rows.push(row);
        // A task only runs while a test lets it.
        e.studio.runtime = Some(tokio::runtime::Builder::new_current_thread().build()?);
        let (sender, sent) = mpsc::channel();
        e.studio.accounts.fixture = Some(sender);
        Ok((e, sent))
    }

    fn turn(e: &mut EditorSession) -> Test {
        let runtime = e.studio.runtime.as_ref().ok_or("runtime")?;
        runtime.block_on(tokio::task::yield_now());
        e.poll_export(&mut Panels::default());
        Ok(())
    }

    fn consent(receiver: &str) -> Command {
        Command::Advise(Consent {
            receiver: receiver.into(),
            text: "The whole text.".into(),
        })
    }

    #[test]
    fn a_text_goes_once_to_the_account_that_was_on_the_screen() -> Test {
        let (mut e, sent) = editor()?;
        let before = e.project.clone();
        let shown = receiver(&e.studio.view).ok_or("receiver")?;
        assert!(shown.contains("Stüdyo") && shown.contains("gpt-model"));
        // Another account was selected after the text was shown.
        e.export_command(consent("Eski hesap"));
        turn(&mut e)?;
        assert!(matches!(e.files.view.export.advice, Advice::Failed(_)));
        assert!(sent.try_recv().is_err());

        e.export_command(consent(&shown));
        let waiting = Advice::Waiting(shown.clone());
        assert_eq!(e.files.view.export.advice, waiting);
        assert!(e.export.busy());
        turn(&mut e)?;
        let id = e.studio.view.accounts.active.ok_or("account")?;
        let requests: Vec<_> = sent.try_iter().collect();
        assert_eq!(requests, [(id, "The whole text.".to_owned())]);
        let answer = Advice::Answer(shown.clone(), "Fixture answer".into());
        assert_eq!(e.files.view.export.advice, answer);
        assert!(!e.export.busy());
        // The answer is a text only: no change, no history and no wider permission.
        assert_eq!(e.project, before);
        assert!(e.studio.view.chat.is_empty() && e.studio.view.shared.is_empty());
        assert!(!e.studio.active() && e.studio.view.review.is_none());

        // Leaving before the task starts sends nothing.
        for leave in [Command::Dismiss, Command::Close(Default::default())] {
            e.export_command(consent(&shown));
            e.export_command(leave);
            turn(&mut e)?;
            assert_eq!(e.files.view.export.advice, Advice::None);
            assert!(sent.try_recv().is_err() && !e.export.busy());
        }
        Ok(())
    }

    #[test]
    fn a_review_without_an_account_or_a_worker_only_says_so() -> Test {
        let (mut e, sent) = editor()?;
        let shown = receiver(&e.studio.view).ok_or("receiver")?;
        e.studio.runtime = None;
        e.export_command(consent(&shown));
        let reason = Advice::Failed(Failure::Worker.to_string());
        assert_eq!(e.files.view.export.advice, reason);
        e.studio.view.accounts.active = None;
        assert!(receiver(&e.studio.view).is_none());
        e.export_command(consent(&shown));
        assert!(matches!(e.files.view.export.advice, Advice::Failed(_)));
        assert!(sent.try_recv().is_err() && !e.export.busy());
        Ok(())
    }

    #[test]
    fn a_project_is_not_saved_in_the_middle_of_a_request() -> Test {
        let dir = tempfile::tempdir()?;
        let (mut e, _sent) = editor()?;
        e.files.folder = dir.path().into();
        let (_answer, result) = oneshot::channel();
        let runtime = e.studio.runtime.as_ref().ok_or("runtime")?;
        let handle = runtime.spawn(std::future::pending());
        e.studio.job = Some(Job { handle, result });
        e.export_command(Command::Check(true));
        let outcome = e.files.view.export.outcome.take();
        assert!(
            matches!(outcome, Some(Err(Refusal::Editor(reason))) if reason.contains("current request"))
        );
        assert!(e.files.view.dirty && std::fs::read_dir(dir.path())?.next().is_none());
        Ok(())
    }
}
