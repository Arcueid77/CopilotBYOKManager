//! Explicit local file selection, authenticated bundle, and one-time import review.
mod format;
mod import;
#[cfg(test)]
mod tests;

use crate::commands::{command_error, ManagedState};
use crate::error::AppError;
use format::{ExportSelection, Exported};
use import::{ImportConfirmation, Imported, Review, ReviewView};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::State;
use zeroize::Zeroizing;

#[derive(Debug, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "camelCase")]
pub enum TransferError {
    BadPassphrase,
    TooLarge,
    InvalidBundle,
    Authentication,
    Encryption,
    InvalidSelection,
    DuplicateNames,
    UnavailableKey,
    ReviewChanged,
    DestinationExists,
    Busy,
    Native(String),
}

type TransferResult<T> = Result<T, TransferError>;

impl From<AppError> for TransferError {
    fn from(error: AppError) -> Self {
        match error {
            AppError::PlanChanged | AppError::PlanUnavailable => Self::ReviewChanged,
            AppError::Busy | AppError::Lock => Self::Busy,
            _ => Self::Native(command_error(error)),
        }
    }
}

#[derive(Default)]
pub(crate) struct Jobs {
    work: Mutex<()>,
    review: Mutex<Option<Review>>,
}

fn file_dialog() -> rfd::FileDialog {
    rfd::FileDialog::new().add_filter("CopilotBYOKManager (*.cbmb)", &["cbmb"])
}

fn export_destination(mut selected: PathBuf) -> TransferResult<PathBuf> {
    if selected.extension().is_none() {
        selected.set_extension("cbmb");
    }
    if !selected
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cbmb"))
    {
        return Err(TransferError::InvalidSelection);
    }
    if selected.exists() {
        return Err(TransferError::DestinationExists);
    }
    Ok(selected)
}

#[tauri::command]
pub async fn export_config_bundle(
    state: State<'_, ManagedState>,
    selection: ExportSelection,
    passphrase: String,
) -> TransferResult<Option<Exported>> {
    let state = state.inner().clone();
    let passphrase = Zeroizing::new(passphrase);
    transfer_job(move || {
        let _job = state
            .transfer
            .work
            .try_lock()
            .map_err(|_| TransferError::Busy)?;
        format::validate_passphrase(&passphrase)?;
        let Some(path) = file_dialog()
            .set_file_name("CopilotBYOKManager.cbmb")
            .save_file()
        else {
            return Ok(None);
        };
        let path = export_destination(path)?;
        let (bundle, summary) = {
            let _write = state.writes.lock().map_err(|_| TransferError::Busy)?;
            let store = state.store()?;
            let _lease = crate::write_lock::WriteLock::acquire(store.path())?;
            let revision = store.revision()?;
            let collected = format::collect(&store, &selection)?;
            if store.revision()? != revision {
                return Err(TransferError::ReviewChanged);
            }
            collected
        };
        let bytes = format::seal(&bundle, &passphrase)?;
        crate::safe_io::write_new_private(&path, &bytes)?;
        Ok(Some(summary))
    })
    .await
}

fn read_bundle(path: &Path, passphrase: &str) -> TransferResult<format::Bundle> {
    let bytes = crate::safe_io::read_optional(path, format::MAX_FILE_BYTES as u64)?
        .ok_or(TransferError::InvalidBundle)?;
    format::open(bytes, passphrase)
}

#[tauri::command]
pub async fn preview_config_bundle(
    state: State<'_, ManagedState>,
    passphrase: String,
) -> TransferResult<Option<ReviewView>> {
    let state = state.inner().clone();
    let passphrase = Zeroizing::new(passphrase);
    transfer_job(move || {
        let _job = state
            .transfer
            .work
            .try_lock()
            .map_err(|_| TransferError::Busy)?;
        *state
            .transfer
            .review
            .lock()
            .map_err(|_| TransferError::Busy)? = None;
        format::validate_passphrase(&passphrase)?;
        let Some(path) = file_dialog().pick_file() else {
            return Ok(None);
        };
        let bundle = read_bundle(&path, &passphrase)?;
        import::review(&state, bundle).map(Some)
    })
    .await
}

#[tauri::command]
pub fn discard_config_bundle(
    state: State<'_, ManagedState>,
    review_id: String,
) -> TransferResult<()> {
    let mut review = state
        .transfer
        .review
        .lock()
        .map_err(|_| TransferError::Busy)?;
    if review.as_ref().is_some_and(|value| value.id == review_id) {
        *review = None;
    }
    Ok(())
}

#[tauri::command]
pub async fn apply_config_bundle(
    state: State<'_, ManagedState>,
    review_id: String,
    confirmation: ImportConfirmation,
) -> TransferResult<Imported> {
    let state = state.inner().clone();
    transfer_job(move || {
        let _job = state
            .transfer
            .work
            .try_lock()
            .map_err(|_| TransferError::Busy)?;
        import::apply(&state, &review_id, confirmation)
    })
    .await
}

async fn transfer_job<T: Send + 'static>(
    job: impl FnOnce() -> TransferResult<T> + Send + 'static,
) -> TransferResult<T> {
    #[cfg(feature = "local-e2e")]
    if crate::test_support::active() {
        return Err(TransferError::Native(
            "Native bundle dialogs are unavailable in isolated validation".into(),
        ));
    }
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|_| TransferError::Native("Local configuration transfer did not finish".into()))?
}
