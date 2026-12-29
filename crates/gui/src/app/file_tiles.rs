//! What a file's tile shows of its transfer, and what a press on it does.

use super::media_ctl::{DestinationForFile, DocumentScope};
use super::transfer_meter::MeterPart;
use super::*;

/// What a command from a file's right-click menu does with the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileTask {
    Open,
    SaveAs,
    /// Fetch it into Velo's own cache and nothing else.
    Keep,
}

/// One command of a file's right-click menu.
#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = message, no_json)]
pub struct FileCommand {
    pub id: gpui::SharedString,
    pub task: FileTask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TransferStage {
    Running,
    Paused,
    Failed,
}

/// Which transfer a control on the tile speaks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TransferHandle {
    Download(DocumentScope, u64),
    Upload(String),
}

/// A file on its way, as its tile draws it.
#[derive(Clone)]
pub(crate) struct FileTransfer {
    pub stage: TransferStage,
    pub label: &'static str,
    /// The ring with its progress, and "0.8 of 1.3 MB" for the line under the
    /// page. Without them the ring only turns and the line has the label.
    pub ring: Option<Entity<MeterPart>>,
    pub amount: Option<Entity<MeterPart>>,
    /// `None` where nothing can be stopped or tried again.
    pub handle: Option<TransferHandle>,
}

/// Whether the system would run this file rather than show it. One click on a
/// tile must not start a program somebody sent.
fn runs_when_opened(path: &std::path::Path) -> bool {
    const PROGRAMS: [&str; 40] = [
        "app", "appimage", "appx", "bat", "cmd", "com", "command", "cpl", "deb", "desktop", "dll",
        "dmg", "exe", "gadget", "hta", "inf", "jar", "js", "jse", "lnk", "msc", "msi", "msix",
        "msp", "pif", "pkg", "ps1", "py", "reg", "rpm", "run", "scf", "scr", "sh", "url", "vb",
        "vbe", "vbs", "wsf", "wsh",
    ];
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| PROGRAMS.contains(&extension.to_ascii_lowercase().as_str()))
}

/// Show a file that has just been fetched or was here already.
pub(super) fn show_file(path: &std::path::Path, cx: &mut App) {
    if runs_when_opened(path) {
        cx.reveal_path(path);
    } else {
        crate::platform::pdf::open(path, cx);
    }
}

impl WhatsAppApp {
    /// The transfer of one message's file, whichever way it goes.
    pub(crate) fn file_transfer(
        &self,
        jid: &str,
        message_id: &str,
        cx: &App,
    ) -> Option<FileTransfer> {
        self.upload_on_tile(jid, message_id, cx)
            .or_else(|| self.download_on_tile(jid, message_id, cx))
            .or_else(|| {
                self.is_downloading(message_id).then(|| FileTransfer {
                    stage: TransferStage::Running,
                    label: crate::tr!(Downloading),
                    ring: None,
                    amount: None,
                    handle: None,
                })
            })
    }

    /// Stop a transfer, or begin a stopped or failed one again.
    pub(crate) fn change_transfer(
        &mut self,
        handle: &TransferHandle,
        again: bool,
        cx: &mut Context<Self>,
    ) {
        match handle {
            TransferHandle::Download(scope, attempt) => {
                self.change_download(scope, *attempt, again, cx)
            }
            TransferHandle::Upload(id) => self.change_upload(id, again, cx),
        }
    }

    /// Open a file from its tile, fetching it first where it is not here.
    pub(crate) fn open_file(&mut self, message_id: &str, cx: &mut Context<Self>) {
        let Some(chat) = self.selected_chat_data() else {
            return;
        };
        let Some(message) = chat.messages.iter().find(|m| m.id == message_id) else {
            return;
        };
        let Some(media) = message
            .media
            .as_ref()
            .filter(|_| !crate::labs::hidden_by_delete(message))
        else {
            return;
        };
        let pdf = crate::components::message_bubble::is_pdf(media);
        let jid = chat.jid.clone();
        if self
            .file_transfer(&jid, message_id, cx)
            .is_some_and(|transfer| transfer.stage != TransferStage::Failed)
        {
            return;
        }
        if !crate::platform::download::SUPPORTS_SAVED_FILE_ACTIONS {
            // The browser keeps and opens files itself.
            self.save_media_for(message_id, DestinationForFile::Cache, cx);
        } else if pdf {
            self.preview_pdf(message_id, cx);
        } else if let Some(path) = self
            .saved_document_path(message_id)
            .filter(|path| path.is_file())
        {
            show_file(&path, cx);
        } else {
            self.save_media_for(message_id, DestinationForFile::Open, cx);
        }
    }

    pub(super) fn run_file_command(&mut self, command: &FileCommand, cx: &mut Context<Self>) {
        match command.task {
            FileTask::Open => self.open_file(&command.id, cx),
            FileTask::SaveAs => self.save_media_as(&command.id, cx),
            FileTask::Keep => self.save_media_for(&command.id, DestinationForFile::Cache, cx),
        }
    }

    /// The picture of a document's first page, decoded once.
    pub(crate) fn page_picture(&self, message: &ChatMessage) -> Option<RetainedImage> {
        let bytes = message.media.as_ref()?.page_picture.as_ref()?;
        // Bytes that are no picture leave the tile its letters.
        self.held_card_image(&message.id, bytes, crate::retained_image::is_page)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_shown_in_its_folder_and_never_started() {
        for name in [
            "setup.exe",
            "Setup.EXE",
            "invoice.pdf.scr",
            "go.ps1",
            "a.lnk",
        ] {
            assert!(runs_when_opened(std::path::Path::new(name)), "{name}");
        }
        for name in ["plan.pdf", "list.xlsx", "exe", "photo.exe.zip"] {
            assert!(!runs_when_opened(std::path::Path::new(name)), "{name}");
        }
    }
}
