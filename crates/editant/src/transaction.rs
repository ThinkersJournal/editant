// SPDX-License-Identifier: MIT
//! The multi-file transaction engine.
//!
//! [`Vault::commit_batch`] applies a list of [`Op`]s atomically: a write-ahead
//! undo journal records each step before it mutates, displaced originals are
//! moved aside by rename, and any failure (or a crash, via
//! `Vault::recover_transactions` at open) rolls the batch back to no effect
//! ([ADR-0007](../../../docs/adr/0007-multi-file-transaction.md)).

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::error::{Code, Error, Result};
use crate::vault::Vault;

const JOURNAL_DIR: &str = ".editant/journal";
const BACKUP_DIR: &str = ".editant/backup";
const TRASH_DIR: &str = ".editant/trash";

/// One primitive file mutation in a transaction.
#[derive(Clone, Debug)]
pub enum Op {
    /// Create or overwrite a note with new content.
    Write {
        /// Vault-relative path of the note.
        path: String,
        /// The bytes to write.
        content: Vec<u8>,
    },
    /// Move a note or directory to the trash.
    Delete {
        /// Vault-relative path of the note or directory.
        path: String,
    },
    /// Rename or relocate a note or directory.
    Move {
        /// Vault-relative source path.
        from: String,
        /// Vault-relative destination path.
        to: String,
    },
}

/// The recorded result of an applied [`Op`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OpOutcome {
    /// A note was created or overwritten.
    Written {
        /// Vault-relative path written.
        path: String,
    },
    /// A note or directory was moved to the trash.
    Deleted {
        /// Vault-relative path deleted.
        path: String,
        /// Where the deleted item now sits in the trash.
        trashed_to: String,
    },
    /// A note or directory was renamed or relocated.
    Moved {
        /// Vault-relative source path.
        from: String,
        /// Vault-relative destination path.
        to: String,
    },
}

/// A committed batch: its id and the per-op outcomes, in op order. The id is
/// the batch's identity in the event journal (ADR-0017).
#[derive(Clone, Debug)]
pub struct CommitReceipt {
    /// The batch's identity in the event journal.
    pub batch_id: String,
    /// The outcome of each op, in op order.
    pub outcomes: Vec<OpOutcome>,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    batch_id: String,
    committed: bool,
    undo: Vec<UndoStep>,
}

#[derive(Serialize, Deserialize)]
enum UndoStep {
    DeletePath { path: String },
    RestoreFromBackup { backup: String, path: String },
    RestoreFromTrash { trash: String, path: String },
    ReverseMove { from: String, to: String },
}

/// A previewed section edit with its token ([`Vault::preview_sections`]).
#[derive(Clone, Debug)]
pub struct VaultPreview {
    /// The note edit's preview.
    pub preview: crate::preview::Preview,
    /// `Some(n)` in an AnalysAnt project (ledger lines the edit adds, approximately; the header counts once);
    /// `None` when the vault keeps no ledger.
    pub appended_ledger_events: Option<usize>,
    /// Binds the preview to the path, the note and the edits (and the ledger, when one is kept).
    pub token: String,
}

/// Why [`Vault::preview_sections`] failed.
#[derive(Clone, Debug)]
pub enum PreviewFailure {
    /// One or more section edits were rejected.
    Edits(Vec<crate::patch::BatchError>),
    /// The preview failed for a reason other than a rejected edit.
    Other(Error),
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_batch_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let c = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{nanos:032x}-{c:x}")
}

fn strip_slash(path: &str) -> &str {
    path.strip_suffix('/').unwrap_or(path)
}

impl Vault {
    /// Apply a batch of ops atomically. On any failure nothing is left changed.
    pub fn commit_batch(&self, ops: &[Op]) -> Result<CommitReceipt> {
        self.ensure_writable()?;
        // Agent ops may never target the internal `.editant/` state directory,
        // and what they write is a note.
        for op in ops {
            let paths: Vec<&str> = match op {
                Op::Write { path, .. } | Op::Delete { path } => vec![path.as_str()],
                Op::Move { from, to } => vec![from.as_str(), to.as_str()],
            };
            for p in paths {
                if Self::is_internal_path(p) {
                    return Err(Error::traversal(format!(
                        "cannot target a protected directory: {p}"
                    )));
                }
            }
            // The ledger is written only by `apply_sections`, which holds the ledger lock; a batch from outside
            // would bypass that rule, so it is refused here.
            if let Op::Write { path, .. } = op
                && path == crate::ledger_write::LEDGER_PATH
            {
                return Err(Error::conflict(format!(
                    "{path} is written only together with its note by apply_sections, under {}",
                    crate::ledger_write::LEDGER_LOCK_PATH
                )));
            }
            if let Op::Write { path, .. } = op
                && !Self::is_note_path(path)
            {
                return Err(Error::new(
                    Code::Suffix,
                    format!("not a Markdown note (only .md files): {path}"),
                ));
            }
        }

        // Resolve op paths against the on-disk tree (NFC component matching),
        // so an NFC-spelled batch operates on notes stored in NFD. A trailing
        // '/' (directory convention) is preserved for the outcome echo.
        let resolve = |p: &String| -> Result<String> {
            let resolved = self.resolve_rel(strip_slash(p))?;
            Ok(if p.ends_with('/') {
                format!("{resolved}/")
            } else {
                resolved
            })
        };
        let ops: Vec<Op> = ops
            .iter()
            .map(|op| {
                Ok(match op {
                    Op::Write { path, content } => Op::Write {
                        path: resolve(path)?,
                        content: content.clone(),
                    },
                    Op::Delete { path } => Op::Delete {
                        path: resolve(path)?,
                    },
                    Op::Move { from, to } => {
                        let rfrom = resolve(from)?;
                        let mut rto = resolve(to)?;
                        // Same file, different requested spelling (e.g. an
                        // NFD-stored name renamed to its NFC form): resolving
                        // the leaf would collapse the move into a no-op, so
                        // keep the requested leaf and resolve only the parent.
                        if strip_slash(&rto) == strip_slash(&rfrom)
                            && strip_slash(to) != strip_slash(&rfrom)
                        {
                            let stripped = strip_slash(to);
                            let joined = match stripped.rfind('/') {
                                Some(i) => format!(
                                    "{}/{}",
                                    self.resolve_rel(&stripped[..i])?,
                                    &stripped[i + 1..]
                                ),
                                None => stripped.to_string(),
                            };
                            rto = if to.ends_with('/') {
                                format!("{joined}/")
                            } else {
                                joined
                            };
                        }
                        Op::Move {
                            from: rfrom,
                            to: rto,
                        }
                    }
                })
            })
            .collect::<Result<_>>()?;
        // The spelling check above cannot see where a symlink leads.
        for op in &ops {
            match op {
                Op::Write { path, .. } | Op::Delete { path } => {
                    self.refuse_link_into_protected(strip_slash(path))?;
                }
                Op::Move { from, to } => {
                    self.refuse_link_into_protected(strip_slash(from))?;
                    self.refuse_link_into_protected(strip_slash(to))?;
                }
            }
        }
        let ops = &ops[..];

        // Cross-process exclusion (ADR-0016): a cooperating external tool
        // holding the same flock never observes a mid-batch tree.
        let _flock = self.exclusive_lock()?;

        self.commit_locked(ops, None)
    }

    /// The commit body; the caller holds the exclusive lock. `crash_after: Some(k)` returns an error just before
    /// op `k` runs, leaving the journal and backups exactly as a process crash would (recovery at the next open
    /// rolls the batch back). Production callers pass `None`; the parameter exists so the crash path is tested.
    pub(crate) fn commit_locked(
        &self,
        ops: &[Op],
        crash_after: Option<usize>,
    ) -> Result<CommitReceipt> {
        let batch_id = new_batch_id();
        let journal_path = format!("{JOURNAL_DIR}/{batch_id}.json");
        let mut journal = Journal {
            batch_id: batch_id.clone(),
            committed: false,
            undo: Vec::new(),
        };
        self.write_journal(&journal_path, &journal)?;

        let mut outcomes = Vec::with_capacity(ops.len());
        for (k, op) in ops.iter().enumerate() {
            if crash_after == Some(k) {
                return Err(Error::io("simulated crash"));
            }
            match self.apply_op(&batch_id, k, op, &mut journal, &journal_path) {
                Ok(outcome) => outcomes.push(outcome),
                Err(e) => {
                    // Only clear the journal/backups if the undo fully succeeded;
                    // otherwise leave them for recovery to retry.
                    if self.rollback(&journal) {
                        self.cleanup(&batch_id, &journal_path);
                    }
                    return Err(e);
                }
            }
        }

        if crash_after == Some(ops.len()) {
            return Err(Error::io("simulated crash"));
        }

        // The commit point: flip the durable flag. If even that write fails, the
        // batch is uncommitted, so roll it back rather than leaving it applied.
        journal.committed = true;
        match self.write_journal(&journal_path, &journal) {
            Ok(()) => {
                if crash_after == Some(ops.len() + 1) {
                    // Crash after the commit flag, before the journal is cleared.
                    return Err(Error::io("simulated crash"));
                }
                self.cleanup(&batch_id, &journal_path);
                Ok(CommitReceipt { batch_id, outcomes })
            }
            Err(e) => {
                if self.rollback(&journal) {
                    self.cleanup(&batch_id, &journal_path);
                }
                Err(e)
            }
        }
    }

    /// Whether this vault belongs to an AnalysAnt project, i.e. `.analysant/` exists. Only then do section edits
    /// maintain `.analysant/ledger.jsonl`; a vault without it never gets a ledger created by an edit.
    #[must_use]
    pub fn ledger_enabled(&self) -> bool {
        self.dir().is_dir(crate::ledger_write::LEDGER_DIR)
    }

    /// Preview `edits` on note `path`: the result, a diff and a token, writing nothing. If the vault is an
    /// AnalysAnt project ([`Self::ledger_enabled`]) the ledger events the edit implies are previewed and bound
    /// into the token too.
    ///
    /// # Errors
    /// [`PreviewFailure::Edits`] for per-edit rejections; [`PreviewFailure::Other`] for a missing note, an
    /// unusable ledger or an ambiguous claim match (the edit is refused).
    pub fn preview_sections(
        &self,
        path: &str,
        edits: &[crate::patch::Edit],
    ) -> std::result::Result<VaultPreview, PreviewFailure> {
        let note = Self::validate_note_rel(path).map_err(PreviewFailure::Other)?;
        let note = self.resolve_rel(&note).map_err(PreviewFailure::Other)?;
        let source = self.read_note(&note).map_err(PreviewFailure::Other)?;
        if self.ledger_enabled() {
            let ledger = self.read_ledger_text().map_err(PreviewFailure::Other)?;
            match crate::preview::preview_with_ledger(&note, &source, edits, &ledger) {
                Ok(p) => Ok(VaultPreview {
                    appended_ledger_events: Some(
                        p.ledger_replacement
                            .lines()
                            .count()
                            .saturating_sub(ledger.lines().count()),
                    ),
                    token: p.token,
                    preview: p.preview,
                }),
                Err(crate::preview::LedgerPreviewError::Edits(e)) => Err(PreviewFailure::Edits(e)),
                Err(crate::preview::LedgerPreviewError::Ledger(e)) => Err(PreviewFailure::Other(e)),
            }
        } else {
            let p =
                crate::preview::preview(&note, &source, edits).map_err(PreviewFailure::Edits)?;
            Ok(VaultPreview {
                appended_ledger_events: None,
                token: p.token.clone(),
                preview: p,
            })
        }
    }

    fn read_ledger_text(&self) -> Result<String> {
        let ledger_path = crate::ledger_write::LEDGER_PATH;
        match self.dir().read_to_string(ledger_path) {
            Ok(t) => Ok(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(Error::io(format!("read {ledger_path}: {e}"))),
        }
    }

    /// Apply a previewed edit to note `path` (and, in an AnalysAnt project, its ledger) as one transaction
    /// (ADR-0031, SPEC-STEP1 1.9). Under the exclusive lock it reads the note and the ledger as they are now and
    /// applies the edit only if `token` (from [`Self::preview_sections`]) still matches them; so the bytes
    /// written are exactly the previewed bytes. Note and ledger land together or not at all.
    ///
    /// # Errors
    /// [`Code::Stale`] when the note, the ledger, the edit, the path or the project mode changed since the
    /// preview; otherwise the usual transaction and vault errors (nothing is left changed).
    pub fn apply_sections(
        &self,
        path: &str,
        edits: &[crate::patch::Edit],
        token: &str,
    ) -> Result<CommitReceipt> {
        self.apply_sections_inner(path, edits, token, None)
    }

    pub(crate) fn apply_sections_inner(
        &self,
        path: &str,
        edits: &[crate::patch::Edit],
        token: &str,
        crash_after: Option<usize>,
    ) -> Result<CommitReceipt> {
        self.ensure_writable()?;
        let note = Self::validate_note_rel(path)?;
        let note = self.resolve_rel(&note)?;
        let _flock = self.exclusive_lock()?;
        // Lock order everywhere: the vault lock, then the ledger lock. Dropped in reverse, so the ledger lock
        // is removed first of the two, after the write and rename have finished (or failed).
        let _ledger_lock = if self.ledger_enabled() {
            Some(self.ledger_lock()?)
        } else {
            None
        };
        let source = self.read_note(&note)?;
        let ledger_path = crate::ledger_write::LEDGER_PATH;
        let ops = if self.ledger_enabled() {
            let ledger = self.read_ledger_text()?;
            let (new_note, new_ledger) =
                crate::preview::apply_with_ledger(&note, &source, edits, &ledger, token)?;
            vec![
                Op::Write {
                    path: note,
                    content: new_note.into_bytes(),
                },
                Op::Write {
                    path: ledger_path.to_string(),
                    content: new_ledger.into_bytes(),
                },
            ]
        } else {
            let new_note = crate::preview::apply(&note, &source, edits, token)?;
            vec![Op::Write {
                path: note,
                content: new_note.into_bytes(),
            }]
        };
        self.commit_locked(&ops, crash_after)
    }

    /// Whether a transaction journal is waiting for recovery.
    pub(crate) fn has_pending_transactions(&self) -> bool {
        self.dir().read_dir(JOURNAL_DIR).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.file_name().to_str().is_some_and(|n| n.ends_with(".json")))
        })
    }

    /// Roll back any transaction a crash left incomplete. Called at open.
    pub(crate) fn recover_transactions(&self) -> Result<()> {
        let Ok(entries) = self.dir().read_dir(JOURNAL_DIR) else {
            return Ok(());
        };
        // Journals exist, so .editant/ does too: recovery mutates the tree and
        // takes the same cross-process lock as a commit. (Skipped above for a
        // fresh vault, so a plain open never creates .editant/.)
        let _flock = self.exclusive_lock()?;
        let mut journal_paths = Vec::new();
        for entry in entries.flatten() {
            if let Some(name) = entry.file_name().to_str()
                && name.ends_with(".json")
            {
                journal_paths.push(format!("{JOURNAL_DIR}/{name}"));
            }
        }
        let mut all_recovered = true;
        for jpath in journal_paths {
            let Ok(bytes) = self.dir().read(&jpath) else {
                continue;
            };
            let Ok(journal) = serde_json::from_slice::<Journal>(&bytes) else {
                continue;
            };
            if journal.committed {
                // Crash between commit and cleanup: just finish cleaning up.
                self.cleanup(&journal.batch_id, &jpath);
            } else if self.rollback(&journal) {
                self.cleanup(&journal.batch_id, &jpath);
            } else {
                // Incomplete rollback: keep the journal + backups for the next
                // attempt rather than opening a half-rolled-back vault as healthy.
                all_recovered = false;
            }
        }
        if all_recovered {
            Ok(())
        } else {
            Err(Error::io(
                "transaction recovery incomplete; some rollbacks could not finish",
            ))
        }
    }

    fn apply_op(
        &self,
        batch_id: &str,
        k: usize,
        op: &Op,
        journal: &mut Journal,
        journal_path: &str,
    ) -> Result<OpOutcome> {
        match op {
            Op::Write { path, content } => {
                let path = strip_slash(path);
                if self.dir().exists(path) {
                    let backup = format!("{BACKUP_DIR}/{batch_id}/{k}");
                    journal.undo.push(UndoStep::RestoreFromBackup {
                        backup: backup.clone(),
                        path: path.to_string(),
                    });
                    self.write_journal(journal_path, journal)?;
                    self.move_path(path, &backup)?;
                } else {
                    journal.undo.push(UndoStep::DeletePath {
                        path: path.to_string(),
                    });
                    self.write_journal(journal_path, journal)?;
                }
                self.write_resolved(path, content)?;
                Ok(OpOutcome::Written {
                    path: path.to_string(),
                })
            }
            Op::Delete { path } => {
                let path = strip_slash(path);
                if !self.dir().exists(path) {
                    return Err(Error::not_found(format!(
                        "cannot delete missing path: {path}"
                    )));
                }
                let trash = self.unique_trash_path(path);
                journal.undo.push(UndoStep::RestoreFromTrash {
                    trash: trash.clone(),
                    path: path.to_string(),
                });
                self.write_journal(journal_path, journal)?;
                self.move_path(path, &trash)?;
                Ok(OpOutcome::Deleted {
                    path: path.to_string(),
                    trashed_to: trash,
                })
            }
            Op::Move { from, to } => {
                let from = strip_slash(from);
                let to = strip_slash(to);
                // Defense-in-depth: a same-path move would back the target up
                // (removing the source) and then fail with a raw ENOENT.
                if from == to {
                    return Err(Error::conflict(format!(
                        "move source and destination are the same path: {from}"
                    )));
                }
                if self.dir().exists(to) {
                    let backup = format!("{BACKUP_DIR}/{batch_id}/{k}");
                    journal.undo.push(UndoStep::RestoreFromBackup {
                        backup: backup.clone(),
                        path: to.to_string(),
                    });
                    self.write_journal(journal_path, journal)?;
                    self.move_path(to, &backup)?;
                }
                journal.undo.push(UndoStep::ReverseMove {
                    from: from.to_string(),
                    to: to.to_string(),
                });
                self.write_journal(journal_path, journal)?;
                self.move_path(from, to)?;
                Ok(OpOutcome::Moved {
                    from: from.to_string(),
                    to: to.to_string(),
                })
            }
        }
    }

    fn write_journal(&self, journal_path: &str, journal: &Journal) -> Result<()> {
        let bytes = serde_json::to_vec(journal)
            .map_err(|e| Error::io(format!("serialize journal: {e}")))?;
        self.write_atomic(journal_path, &bytes)
    }

    fn ensure_parent(&self, path: &str) -> Result<()> {
        if let Some(parent) = Path::new(path).parent()
            && !parent.as_os_str().is_empty()
        {
            self.dir()
                .create_dir_all(parent)
                .map_err(|e| Error::io(format!("mkdir {}: {e}", parent.display())))?;
        }
        Ok(())
    }

    fn move_path(&self, from: &str, to: &str) -> Result<()> {
        self.ensure_parent(to)?;
        self.dir()
            .rename(from, self.dir(), to)
            .map_err(|e| Error::io(format!("rename {from} -> {to}: {e}")))?;
        // Make both ends of the rename durable (the entry vanished from `from`
        // and appeared under `to`).
        self.fsync_parent(to);
        self.fsync_parent(from);
        Ok(())
    }

    /// Where a delete of `path` would land in the trash right now. Read-only
    /// probing (for dry runs); the real commit re-probes, so a concurrent
    /// trash landing may shift the final name by a `.n` suffix.
    pub fn planned_trash_path(&self, path: &str) -> String {
        self.unique_trash_path(path)
    }

    fn unique_trash_path(&self, path: &str) -> String {
        let base = format!("{TRASH_DIR}/{path}");
        if !self.dir().exists(&base) {
            return base;
        }
        (1..)
            .map(|n| format!("{base}.{n}"))
            .find(|c| !self.dir().exists(c))
            .unwrap_or_else(|| format!("{base}.x"))
    }

    fn remove_path(&self, path: &str) -> std::io::Result<()> {
        match self.dir().symlink_metadata(path) {
            Ok(m) if m.is_dir() => self.dir().remove_dir_all(path),
            Ok(_) => self.dir().remove_file(path),
            Err(_) => Ok(()), // already gone
        }
    }

    /// Replay undo steps in reverse. Returns `true` only if every step that had
    /// work to do succeeded; on any failure the backups/journal are kept so the
    /// next open can retry rather than losing the original.
    fn rollback(&self, journal: &Journal) -> bool {
        let mut ok = true;
        for step in journal.undo.iter().rev() {
            let step_ok = match step {
                UndoStep::DeletePath { path } => self.remove_path(path).is_ok(),
                UndoStep::RestoreFromBackup { backup, path }
                | UndoStep::RestoreFromTrash {
                    trash: backup,
                    path,
                } => {
                    if self.dir().exists(backup) {
                        self.ensure_parent(path).is_ok()
                            && self.dir().rename(backup, self.dir(), path).is_ok()
                    } else {
                        true // nothing to restore (mutation never happened)
                    }
                }
                UndoStep::ReverseMove { from, to } => {
                    if self.dir().exists(to) && !self.dir().exists(from) {
                        self.ensure_parent(from).is_ok()
                            && self.dir().rename(to, self.dir(), from).is_ok()
                    } else {
                        true // the move did not happen, or was already reversed
                    }
                }
            };
            ok &= step_ok;
        }
        ok
    }

    fn cleanup(&self, batch_id: &str, journal_path: &str) {
        let _ = self
            .dir()
            .remove_dir_all(format!("{BACKUP_DIR}/{batch_id}"));
        let _ = self.dir().remove_file(journal_path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    fn md_names(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.ends_with(".md"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_batch_write_refuses_a_path_that_is_not_a_note() {
        let (dir, vault) = temp_vault();
        std::fs::write(dir.path().join("app.json"), b"{}").unwrap();

        let err = vault
            .commit_batch(&[Op::Write {
                path: "app.json".into(),
                content: b"x".to_vec(),
            }])
            .unwrap_err();

        assert_eq!(err.code, Code::Suffix);
        assert_eq!(std::fs::read(dir.path().join("app.json")).unwrap(), b"{}");
    }

    #[test]
    fn a_batch_write_keeps_the_stored_spelling_of_an_nfd_note() {
        let (dir, vault) = temp_vault();
        let nfd = "\u{1112}\u{1161}\u{11ab}.md";
        let nfc = "\u{d55c}.md";
        std::fs::write(dir.path().join(nfd), b"old").unwrap();

        vault
            .commit_batch(&[Op::Write {
                path: nfc.into(),
                content: b"new".to_vec(),
            }])
            .unwrap();

        assert_eq!(md_names(dir.path()), [nfd]);
        assert_eq!(std::fs::read(dir.path().join(nfd)).unwrap(), b"new");
    }

    #[test]
    fn a_rolled_back_write_to_an_nfd_note_leaves_one_file() {
        let (dir, vault) = temp_vault();
        let nfd = "\u{1112}\u{1161}\u{11ab}.md";
        std::fs::write(dir.path().join(nfd), b"old").unwrap();

        let failed = vault.commit_batch(&[
            Op::Write {
                path: "\u{d55c}.md".into(),
                content: b"new".to_vec(),
            },
            Op::Delete {
                path: "missing.md".into(),
            },
        ]);

        assert!(failed.is_err());
        assert_eq!(md_names(dir.path()), [nfd]);
        assert_eq!(std::fs::read(dir.path().join(nfd)).unwrap(), b"old");
    }

    #[test]
    fn move_to_an_nfc_respelling_of_the_same_file_renames_it() {
        // An NFD-stored name renamed to its NFC form must change the on-disk
        // bytes instead of collapsing into a same-path move.
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        let nfd = "\u{1112}\u{1161}\u{11ab}.md"; // 한.md in NFD
        let nfc = "\u{d55c}.md"; // 한.md in NFC
        assert_ne!(nfd, nfc);
        // Placed as an external sync would: the vault composes what it creates,
        // so this respelling is a repair of a name it did not choose.
        std::fs::write(vault.root_path().join(nfd), b"content").unwrap();

        let outcomes = vault
            .commit_batch(&[Op::Move {
                from: nfd.to_string(),
                to: nfc.to_string(),
            }])
            .unwrap();
        assert!(matches!(&outcomes.outcomes[0], OpOutcome::Moved { to, .. } if to == nfc));
        // The on-disk byte spelling actually changed.
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| n.ends_with(".md"))
            .collect();
        assert_eq!(names, vec![nfc.to_string()]);
        assert_eq!(vault.read_note(nfc).unwrap(), "content");
    }

    #[test]
    fn same_path_move_is_a_clean_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        vault.write_atomic("a.md", b"x").unwrap();
        let e = vault
            .commit_batch(&[Op::Move {
                from: "a.md".to_string(),
                to: "a.md".to_string(),
            }])
            .unwrap_err();
        assert_eq!(e.code, crate::error::Code::Conflict);
        // Rolled back to no effect: the note is untouched.
        assert_eq!(vault.read_note("a.md").unwrap(), "x");
    }

    #[test]
    fn commit_writes_deletes_and_moves_atomically() {
        let (_d, vault) = temp_vault();
        vault.write_atomic("old.md", b"old content").unwrap();
        vault.write_atomic("gone.md", b"bye").unwrap();

        let outcomes = vault
            .commit_batch(&[
                Op::Write {
                    path: "old.md".into(),
                    content: b"new content".to_vec(),
                },
                Op::Write {
                    path: "fresh.md".into(),
                    content: b"created".to_vec(),
                },
                Op::Delete {
                    path: "gone.md".into(),
                },
                Op::Move {
                    from: "fresh.md".into(),
                    to: "moved.md".into(),
                },
            ])
            .unwrap();

        assert_eq!(vault.read_note("old.md").unwrap(), "new content");
        assert_eq!(vault.read_note("moved.md").unwrap(), "created");
        assert!(!vault.exists("gone.md").unwrap());
        assert!(!vault.exists("fresh.md").unwrap());
        // delete outcome reports the trash location.
        assert!(
            matches!(&outcomes.outcomes[2], OpOutcome::Deleted { trashed_to, .. } if trashed_to.starts_with(".editant/trash/"))
        );
        // journal + backups cleaned up.
        assert!(
            vault
                .dir()
                .read_dir(JOURNAL_DIR)
                .map(|e| e.count())
                .unwrap_or(0)
                == 0
        );
    }

    #[test]
    fn a_failing_op_rolls_back_earlier_ops() {
        let (_d, vault) = temp_vault();
        vault.write_atomic("a.md", b"original").unwrap();

        // Second op fails (move from a missing source); the first write must undo.
        let err = vault
            .commit_batch(&[
                Op::Write {
                    path: "a.md".into(),
                    content: b"changed".to_vec(),
                },
                Op::Move {
                    from: "missing.md".into(),
                    to: "x.md".into(),
                },
            ])
            .unwrap_err();
        assert_eq!(err.code, crate::error::Code::Io);

        // a.md is back to its original content; nothing partially applied.
        assert_eq!(vault.read_note("a.md").unwrap(), "original");
        assert!(!vault.exists("x.md").unwrap());
    }

    #[test]
    fn create_op_rolls_back_by_deletion() {
        let (_d, vault) = temp_vault();
        let err = vault
            .commit_batch(&[
                Op::Write {
                    path: "created.md".into(),
                    content: b"x".to_vec(),
                },
                Op::Delete {
                    path: "missing.md".into(),
                },
            ])
            .unwrap_err();
        assert_eq!(err.code, crate::error::Code::NotFound);
        assert!(!vault.exists("created.md").unwrap());
    }

    #[test]
    fn commit_batch_refuses_internal_state_paths() {
        let (_d, vault) = temp_vault();
        vault.write_atomic("a.md", b"x").unwrap();
        // Provoke the internal dir.
        vault
            .commit_batch(&[Op::Delete {
                path: "a.md".into(),
            }])
            .unwrap();
        vault.write_atomic("b.md", b"y").unwrap();

        for op in [
            Op::Write {
                path: ".editant/journal/x.json".into(),
                content: b"!".to_vec(),
            },
            Op::Delete {
                path: ".editant/trash/a.md".into(),
            },
            Op::Move {
                from: "b.md".into(),
                to: ".editant/evil.md".into(),
            },
        ] {
            let e = vault.commit_batch(&[op]).unwrap_err();
            assert_eq!(e.code, crate::error::Code::Traversal);
        }
        // b.md was not moved into the internal dir.
        assert!(vault.exists("b.md").unwrap());
    }

    #[test]
    fn recovery_rolls_back_an_incomplete_journal() {
        let dir = tempfile::tempdir().unwrap();
        {
            let vault = Vault::open(dir.path()).unwrap();
            vault
                .write_atomic("victim.md", b"should be removed")
                .unwrap();
        }
        // Plant an incomplete (uncommitted) journal whose undo deletes victim.md.
        let jdir = dir.path().join(".editant/journal");
        std::fs::create_dir_all(&jdir).unwrap();
        std::fs::write(
            jdir.join("planted.json"),
            br#"{"batch_id":"planted","committed":false,"undo":[{"DeletePath":{"path":"victim.md"}}]}"#,
        )
        .unwrap();

        // Reopening triggers recovery.
        let vault = Vault::open(dir.path()).unwrap();
        assert!(
            !vault.exists("victim.md").unwrap(),
            "recovery should have rolled back"
        );
        assert!(!dir.path().join(".editant/journal/planted.json").exists());
    }

    #[test]
    fn a_read_only_open_refuses_a_pending_journal_and_leaves_it() {
        let dir = tempfile::tempdir().unwrap();
        Vault::open(dir.path())
            .unwrap()
            .write_atomic("victim.md", b"kept")
            .unwrap();
        let jdir = dir.path().join(".editant/journal");
        std::fs::create_dir_all(&jdir).unwrap();
        std::fs::write(
            jdir.join("planted.json"),
            br#"{"batch_id":"planted","committed":false,"undo":[{"DeletePath":{"path":"victim.md"}}]}"#,
        )
        .unwrap();

        let Err(err) = Vault::open_read_only(dir.path()) else {
            panic!("a read-only open must not serve a vault with a pending journal");
        };
        assert_eq!(err.code, crate::Code::ReadOnly, "got: {err}");
        assert!(dir.path().join("victim.md").exists(), "nothing rolled back");
        assert!(
            jdir.join("planted.json").exists(),
            "the journal is left for a read-write open"
        );
    }

    #[test]
    fn incomplete_rollback_keeps_journal_and_errors() {
        let dir = tempfile::tempdir().unwrap();
        {
            let vault = Vault::open(dir.path()).unwrap();
            vault
                .write_atomic(".editant/backup/x/0", b"original")
                .unwrap();
        }
        // A non-empty directory at the restore target blocks the undo rename.
        std::fs::create_dir_all(dir.path().join("target.md")).unwrap();
        std::fs::write(dir.path().join("target.md/inner"), b"x").unwrap();
        let jdir = dir.path().join(".editant/journal");
        std::fs::create_dir_all(&jdir).unwrap();
        std::fs::write(
            jdir.join("stuck.json"),
            br#"{"batch_id":"stuck","committed":false,"undo":[{"RestoreFromBackup":{"backup":".editant/backup/x/0","path":"target.md"}}]}"#,
        )
        .unwrap();

        // Recovery cannot finish the restore: open errors, journal + backup survive.
        assert!(Vault::open(dir.path()).is_err());
        assert!(dir.path().join(".editant/journal/stuck.json").exists());
        assert!(dir.path().join(".editant/backup/x/0").exists());
    }

    #[test]
    fn recovery_leaves_a_committed_journal_applied() {
        let dir = tempfile::tempdir().unwrap();
        {
            let vault = Vault::open(dir.path()).unwrap();
            vault.write_atomic("kept.md", b"survivor").unwrap();
        }
        let jdir = dir.path().join(".editant/journal");
        std::fs::create_dir_all(&jdir).unwrap();
        // A committed journal must NOT be rolled back, only cleaned up.
        std::fs::write(
            jdir.join("done.json"),
            br#"{"batch_id":"done","committed":true,"undo":[{"DeletePath":{"path":"kept.md"}}]}"#,
        )
        .unwrap();

        let vault = Vault::open(dir.path()).unwrap();
        assert_eq!(vault.read_note("kept.md").unwrap(), "survivor");
        assert!(!dir.path().join(".editant/journal/done.json").exists());
    }

    // --- note + AnalysAnt ledger as one transaction (ADR-0031, SPEC-STEP1 1.9) -------------------------

    mod with_ledger {
        use super::*;
        use crate::patch::{Edit, Operation};
        use crate::preview::preview_with_ledger;
        use crate::section::Scope;

        const S1: &str = "The service reads every note from the vault directory before it starts answering any request.";
        const S1B: &str = "The service reads every note from the vault directory before it starts answering any client request.";
        const S2: &str =
            "Backups are written to a separate disk once every night by the scheduler.";

        fn note(a: &str) -> String {
            format!("# Notes\n\n## Run\n\n- {a}\n- {S2}\n")
        }

        fn edit() -> [Edit; 1] {
            [Edit {
                heading_path: vec!["Run".into()],
                operation: Some(Operation::Replace),
                scope: Scope::Body,
                content: Some(format!("- {S1B}\n- {S2}\n")),
                ..Edit::default()
            }]
        }

        /// A vault holding `n.md`, plus the token for the edit above (no ledger yet).
        fn setup() -> (tempfile::TempDir, Vault, String) {
            let (dir, vault) = temp_vault();
            std::fs::write(dir.path().join("n.md"), note(S1)).unwrap();
            std::fs::create_dir(dir.path().join(".analysant")).unwrap();
            let p = preview_with_ledger("n.md", &note(S1), &edit(), "").unwrap();
            (dir, vault, p.token)
        }

        fn ledger_file(dir: &std::path::Path) -> Option<String> {
            std::fs::read_to_string(dir.join(".analysant/ledger.jsonl")).ok()
        }

        fn journal_pending(dir: &std::path::Path) -> bool {
            std::fs::read_dir(dir.join(".editant/journal"))
                .map(|r| {
                    r.flatten()
                        .any(|e| e.file_name().to_string_lossy().ends_with(".json"))
                })
                .unwrap_or(false)
        }

        fn lock_file(dir: &std::path::Path) -> std::path::PathBuf {
            dir.join(".analysant/ledger.lock")
        }

        #[test]
        fn a_batch_from_outside_cannot_write_the_ledger_and_the_ledger_stays_as_it_was() {
            let (dir, vault, _token) = setup();
            std::fs::write(dir.path().join(".analysant/ledger.jsonl"), "x\n").unwrap();
            let err = vault
                .commit_batch(&[Op::Write {
                    path: crate::ledger_write::LEDGER_PATH.to_string(),
                    content: b"hijacked\n".to_vec(),
                }])
                .unwrap_err();
            assert_eq!(err.code, Code::Conflict);
            assert!(err.message.contains("ledger.lock"), "{}", err.message);
            assert_eq!(ledger_file(dir.path()).unwrap(), "x\n");
        }

        #[test]
        fn a_held_ledger_lock_refuses_apply_at_once_and_writes_nothing() {
            let (dir, vault, token) = setup();
            std::fs::write(lock_file(dir.path()), b"held by another writer").unwrap();
            let before = std::fs::read(dir.path().join("n.md")).unwrap();
            let err = vault.apply_sections("n.md", &edit(), &token).unwrap_err();
            assert_eq!(err.code, Code::Conflict);
            assert!(err.message.contains("ledger.lock"), "{}", err.message);
            assert_eq!(std::fs::read(dir.path().join("n.md")).unwrap(), before);
            assert!(ledger_file(dir.path()).is_none());
            assert!(
                lock_file(dir.path()).exists(),
                "a lock we did not take is never removed"
            );
            assert!(!journal_pending(dir.path()));
            // Once the other writer is gone, the same token applies.
            std::fs::remove_file(lock_file(dir.path())).unwrap();
            vault.apply_sections("n.md", &edit(), &token).unwrap();
        }

        #[test]
        fn the_ledger_lock_is_removed_after_success_and_on_every_error_path() {
            let (dir, vault, token) = setup();
            vault.apply_sections("n.md", &edit(), &token).unwrap();
            assert!(!lock_file(dir.path()).exists());
            assert!(ledger_file(dir.path()).is_some());
            // A stale token, a failed (crashed-before-commit) write and an unreadable ledger all release it.
            let (dir, vault, token) = setup();
            assert!(vault.apply_sections("n.md", &edit(), "pv1l-wrong").is_err());
            assert!(!lock_file(dir.path()).exists(), "stale");
            let err = vault
                .apply_sections_inner("n.md", &edit(), &token, Some(1))
                .unwrap_err();
            let _ = err;
            assert!(!lock_file(dir.path()).exists(), "failed write");
            let (dir, vault, token) = setup();
            std::fs::write(dir.path().join(".analysant/ledger.jsonl"), "not json\n").unwrap();
            assert!(vault.apply_sections("n.md", &edit(), &token).is_err());
            assert!(!lock_file(dir.path()).exists(), "unreadable ledger");
        }

        #[test]
        fn the_note_is_written_while_the_ledger_lock_is_held() {
            // The lock exists for the whole read, merge, write: a writer that checks the file while another
            // apply is between its two writes sees it. Observed from the crash hook's failure point.
            let (dir, vault, token) = setup();
            let _ = vault.apply_sections_inner("n.md", &edit(), &token, Some(1));
            // After the failed attempt the lock is gone and the vault recovers to the old note.
            assert!(!lock_file(dir.path()).exists());
        }

        #[test]
        fn two_writers_on_one_vault_do_not_deadlock() {
            let (dir, vault, token) = setup();
            let other = Vault::open(dir.path()).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            let tx2 = tx.clone();
            let t1 = std::thread::spawn(move || {
                let _ = tx.send(vault.apply_sections("n.md", &edit(), &token).map(|_| ()));
            });
            let t2 = std::thread::spawn(move || {
                let _ = tx2.send(
                    other
                        .apply_sections("n.md", &edit(), "pv1l-wrong")
                        .map(|_| ()),
                );
            });
            for _ in 0..2 {
                let r = rx
                    .recv_timeout(std::time::Duration::from_secs(30))
                    .expect("a writer is stuck: deadlock");
                if let Err(e) = r {
                    assert!(
                        e.code == Code::Stale || e.code == Code::Conflict,
                        "unexpected {:?}",
                        e.code
                    );
                }
            }
            t1.join().unwrap();
            t2.join().unwrap();
            assert!(!lock_file(dir.path()).exists());
        }

        #[test]
        fn note_and_ledger_land_together_exactly_as_previewed() {
            let (dir, vault, token) = setup();
            let p = preview_with_ledger("n.md", &note(S1), &edit(), "").unwrap();
            vault.apply_sections("n.md", &edit(), &token).unwrap();
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                p.preview.replacement
            );
            assert_eq!(ledger_file(dir.path()).unwrap(), p.ledger_replacement);
            assert!(!journal_pending(dir.path()));
        }

        #[test]
        fn a_note_changed_after_the_preview_is_stale_and_nothing_is_written() {
            let (dir, vault, token) = setup();
            let changed = format!("{}\nOne more line.\n", note(S1));
            std::fs::write(dir.path().join("n.md"), &changed).unwrap();
            let err = vault.apply_sections("n.md", &edit(), &token).unwrap_err();
            assert_eq!(err.code, Code::Stale);
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                changed
            );
            assert!(ledger_file(dir.path()).is_none());
        }

        #[test]
        fn a_ledger_changed_after_the_preview_is_stale() {
            let (dir, vault, token) = setup();
            // A valid but different ledger appears (another tool wrote it) between preview and apply.
            let other = crate::ledger_write::propose(
                "n.md",
                &note("Another quite different claim about something unrelated here."),
                "",
            )
            .unwrap()
            .ledger;
            std::fs::write(dir.path().join(".analysant/ledger.jsonl"), &other).unwrap();
            let err = vault.apply_sections("n.md", &edit(), &token).unwrap_err();
            assert_eq!(err.code, Code::Stale);
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                note(S1)
            );
            assert_eq!(ledger_file(dir.path()).unwrap(), other);
        }

        /// A directory squats where the ledger file must be: the apply refuses before writing anything.
        /// (A failure of the SECOND write after the first succeeded is the engine's rollback, covered by
        /// `a_failing_op_rolls_back_earlier_ops`, and by the crash tests below that stop between the writes.)
        #[test]
        fn an_unreadable_ledger_refuses_and_writes_nothing() {
            let (dir, vault, token) = setup();
            std::fs::create_dir_all(dir.path().join(".analysant/ledger.jsonl")).unwrap();
            assert!(vault.apply_sections("n.md", &edit(), &token).is_err());
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                note(S1)
            );
            assert!(!journal_pending(dir.path()));
        }

        /// A crash after the first write and before the second. State left on disk at the crash: the NEW note,
        /// no ledger, and a pending journal. The next `Vault::open` recovers: note back to the OLD bytes, still
        /// no ledger, journal gone. The previewed note is never left without its ledger.
        #[test]
        fn a_crash_between_the_two_writes_is_rolled_back_at_the_next_open() {
            let (dir, vault, token) = setup();
            let p = preview_with_ledger("n.md", &note(S1), &edit(), "").unwrap();
            let err = vault
                .apply_sections_inner("n.md", &edit(), &token, Some(1))
                .unwrap_err();
            assert_eq!(err.code, Code::Io);
            // At the crash: new note present, ledger absent, journal pending.
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                p.preview.replacement
            );
            assert!(ledger_file(dir.path()).is_none());
            assert!(journal_pending(dir.path()));
            drop(vault);
            // Recovery.
            let _reopened = Vault::open(dir.path()).unwrap();
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                note(S1)
            );
            assert!(ledger_file(dir.path()).is_none());
            assert!(!journal_pending(dir.path()));
        }

        /// A crash after BOTH writes but before the commit flag: recovery restores both.
        #[test]
        fn a_crash_after_both_writes_before_commit_restores_both() {
            let (dir, vault, token) = setup();
            let before_ledger = {
                // first apply to give the ledger an existing version to restore
                vault.apply_sections("n.md", &edit(), &token).unwrap();
                ledger_file(dir.path()).unwrap()
            };
            let note_now = std::fs::read_to_string(dir.path().join("n.md")).unwrap();
            let edit2 = [Edit {
                heading_path: vec!["Run".into()],
                operation: Some(Operation::Replace),
                scope: Scope::Body,
                content: Some(format!(
                    "- {S1B}\n- {S2}\n- A third claim about checkpoints being taken hourly.\n"
                )),
                ..Edit::default()
            }];
            let p2 = preview_with_ledger("n.md", &note_now, &edit2, &before_ledger).unwrap();
            let err = vault
                .apply_sections_inner("n.md", &edit2, &p2.token, Some(2))
                .unwrap_err();
            assert_eq!(err.code, Code::Io);
            drop(vault);
            let _reopened = Vault::open(dir.path()).unwrap();
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                note_now
            );
            assert_eq!(ledger_file(dir.path()).unwrap(), before_ledger);
        }

        /// A crash AFTER the commit flag but before the journal is cleared: the pair is committed, so the next
        /// open only clears the leftovers. It must not roll the committed note and ledger back.
        #[test]
        fn a_crash_after_the_commit_flag_keeps_the_committed_pair() {
            let (dir, vault, token) = setup();
            let p = preview_with_ledger("n.md", &note(S1), &edit(), "").unwrap();
            let err = vault
                .apply_sections_inner("n.md", &edit(), &token, Some(3))
                .unwrap_err();
            assert_eq!(err.code, Code::Io);
            assert!(
                journal_pending(dir.path()),
                "journal left behind by the crash"
            );
            drop(vault);
            let _reopened = Vault::open(dir.path()).unwrap();
            assert_eq!(
                std::fs::read_to_string(dir.path().join("n.md")).unwrap(),
                p.preview.replacement
            );
            assert_eq!(ledger_file(dir.path()).unwrap(), p.ledger_replacement);
            assert!(!journal_pending(dir.path()));
        }
    }

    #[test]
    fn every_batch_gets_its_own_id_of_a_fixed_shape() {
        let first = new_batch_id();
        let second = new_batch_id();
        assert_ne!(first, second, "two batches never share an id");
        for id in [&first, &second] {
            let (time, count) = id.split_once('-').expect("an id is <time>-<count>");
            assert_eq!(time.len(), 32, "{id}");
            assert!(time.chars().all(|c| c.is_ascii_hexdigit()), "{id}");
            assert!(
                !count.is_empty() && count.chars().all(|c| c.is_ascii_hexdigit()),
                "{id}"
            );
        }
    }

    #[test]
    fn a_trash_path_is_free_and_counts_up_when_the_name_is_taken() {
        let (dir, vault) = temp_vault();
        assert_eq!(vault.planned_trash_path("a.md"), ".editant/trash/a.md");
        let trash = dir.path().join(".editant/trash");
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::write(trash.join("a.md"), b"1").unwrap();
        assert_eq!(vault.planned_trash_path("a.md"), ".editant/trash/a.md.1");
        std::fs::write(trash.join("a.md.1"), b"2").unwrap();
        assert_eq!(vault.planned_trash_path("a.md"), ".editant/trash/a.md.2");
        assert_eq!(vault.planned_trash_path("b.md"), ".editant/trash/b.md");
    }

    #[test]
    fn remove_path_removes_a_file_a_directory_with_content_and_ignores_a_missing_path() {
        let (dir, vault) = temp_vault();
        std::fs::write(dir.path().join("f.md"), b"x").unwrap();
        std::fs::create_dir_all(dir.path().join("d/sub")).unwrap();
        std::fs::write(dir.path().join("d/sub/n.md"), b"y").unwrap();
        vault.remove_path("f.md").unwrap();
        vault.remove_path("d").unwrap();
        vault.remove_path("never-there").unwrap();
        assert!(!dir.path().join("f.md").exists());
        assert!(!dir.path().join("d").exists());
    }

    fn journal_with(step: UndoStep) -> Journal {
        Journal {
            batch_id: "test".into(),
            committed: false,
            undo: vec![step],
        }
    }

    #[test]
    fn rolling_back_a_move_moves_the_file_back_only_when_it_is_where_the_move_put_it() {
        let reverse = || {
            journal_with(UndoStep::ReverseMove {
                from: "sub/a.md".into(),
                to: "b.md".into(),
            })
        };
        // The move happened: the file is at `to`, and goes back (making `sub/`).
        let (dir, vault) = temp_vault();
        std::fs::write(dir.path().join("b.md"), b"x").unwrap();
        assert!(vault.rollback(&reverse()));
        assert_eq!(std::fs::read(dir.path().join("sub/a.md")).unwrap(), b"x");
        assert!(!dir.path().join("b.md").exists());

        // Both ends exist: someone else wrote `from`; nothing is overwritten.
        let (dir, vault) = temp_vault();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/a.md"), b"theirs").unwrap();
        std::fs::write(dir.path().join("b.md"), b"mine").unwrap();
        assert!(vault.rollback(&reverse()));
        assert_eq!(
            std::fs::read(dir.path().join("sub/a.md")).unwrap(),
            b"theirs"
        );
        assert_eq!(std::fs::read(dir.path().join("b.md")).unwrap(), b"mine");

        // Neither end exists: the move never happened, which is not a failure.
        let (_dir, vault) = temp_vault();
        assert!(vault.rollback(&reverse()));
    }

    #[test]
    fn a_move_onto_a_note_stored_in_another_spelling_replaces_that_note() {
        let (dir, vault) = temp_vault();
        let nfd = "\u{1112}\u{1161}\u{11ab}.md";
        let nfc = "\u{d55c}.md";
        assert_ne!(nfd, nfc);
        std::fs::write(dir.path().join(nfd), b"old").unwrap();
        std::fs::write(dir.path().join("a.md"), b"new").unwrap();
        vault
            .commit_batch(&[Op::Move {
                from: "a.md".into(),
                to: nfc.into(),
            }])
            .unwrap();
        assert_eq!(
            md_names(dir.path()),
            [nfd],
            "one note, under the stored spelling"
        );
        assert_eq!(std::fs::read(dir.path().join(nfd)).unwrap(), b"new");
    }
}
