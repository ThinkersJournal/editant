// SPDX-License-Identifier: MIT
//! The vault: a capability-jailed directory of notes.
//!
//! Every file operation goes through a [`cap_std`] `Dir` opened on the vault
//! root, so a path can never resolve outside it — even through a symlink or to a
//! not-yet-existing target ([ADR-0006](../../../docs/adr/0006-vault-path-jail-and-atomic-write.md)).
//! A lexical pre-check rejects `..`, absolute paths, and the vault root itself
//! with a precise [`Code::Traversal`] error before the `Dir` is touched.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::Dir;
use cap_tempfile::TempFile;

use crate::error::{Code, Error, Result};
use crate::text::nfc;

/// The server's internal state directory, off-limits to agent note operations.
pub(crate) const INTERNAL_DIR: &str = ".editant";

/// The git repository metadata directory. Off-limits like `.editant/`: a note
/// operation writing into `.git/` could corrupt the repository
/// ([ADR-0016](../../../docs/adr/0016-git-sync-integration.md)).
const GIT_DIR: &str = ".git";

/// Directories no agent note operation may target.
const PROTECTED_DIRS: [&str; 2] = [INTERNAL_DIR, GIT_DIR];

/// The cross-process lock file, inside the internal state directory.
const LOCK_FILE: &str = ".editant/lock";

/// Maximum bytes in one path component (file or directory name). Matches the
/// common filesystem `NAME_MAX`, so an over-long name is a validation error
/// rather than a raw `ENAMETOOLONG` at commit time.
const MAX_PATH_COMPONENT_BYTES: usize = 255;

/// A capability-jailed handle to a vault root directory.
pub struct Vault {
    root: Dir,
    root_path: PathBuf,
    /// Every write entry point refuses with [`Code::ReadOnly`] when set.
    read_only: bool,
}

/// RAII guard for `.analysant/ledger.lock`: the file is removed when the guard drops, on success and on every
/// error path. A crash leaves it behind on purpose (see [`Vault::ledger_lock`]).
pub struct LedgerLock {
    dir: cap_std::fs::Dir,
}

impl Drop for LedgerLock {
    fn drop(&mut self) {
        let _ = self.dir.remove_file(crate::ledger_write::LEDGER_LOCK_PATH);
    }
}

/// RAII guard for the cross-process vault lock; the OS lock is released when
/// the guard (and its file handle) drops.
pub struct VaultLock {
    _file: std::fs::File,
}

impl Vault {
    /// Open the vault at `path`. Fails if it does not exist or is not a
    /// directory. Rolls back any transaction left incomplete by a crash.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let vault = Self::open_dir(path.as_ref(), false)?;
        vault.recover_transactions()?;
        Ok(vault)
    }

    /// Open the vault at `path` for reading only (ADR-0030): every write entry
    /// point refuses with [`Code::ReadOnly`]. Recovery would mutate the tree, so
    /// a pending transaction journal fails the open instead.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let vault = Self::open_dir(path.as_ref(), true)?;
        if vault.has_pending_transactions() {
            return Err(Error::new(
                Code::ReadOnly,
                format!(
                    "vault {} has an unrecovered transaction; open it read-write once to recover",
                    path.as_ref().display()
                ),
            ));
        }
        Ok(vault)
    }

    fn open_dir(path: &Path, read_only: bool) -> Result<Self> {
        let root = Dir::open_ambient_dir(path, ambient_authority())
            .map_err(|e| Error::io(format!("cannot open vault {}: {e}", path.display())))?;
        Ok(Self {
            root,
            root_path: path.to_path_buf(),
            read_only,
        })
    }

    /// [`Code::ReadOnly`] when the vault was opened read-only.
    pub(crate) fn ensure_writable(&self) -> Result<()> {
        if self.read_only {
            return Err(Error::new(Code::ReadOnly, "this vault is read-only"));
        }
        Ok(())
    }

    /// Whether the vault was opened with [`Vault::open_read_only`].
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// The filesystem path the vault was opened at (for diagnostics).
    #[must_use]
    pub fn root_path(&self) -> &Path {
        &self.root_path
    }

    /// The capability-jailed directory handle (crate-internal).
    pub(crate) fn dir(&self) -> &Dir {
        &self.root
    }

    /// Best-effort fsync of the parent directory of `rel`, so a `rename` that
    /// published `rel` survives a power loss. `rel` is already validated/jailed,
    /// so opening it under the (trusted) vault root is safe.
    pub(crate) fn fsync_parent(&self, rel: &str) {
        let parent = Path::new(rel)
            .parent()
            .filter(|p| !p.as_os_str().is_empty());
        let dir = parent.map_or_else(|| self.root_path.clone(), |p| self.root_path.join(p));
        let _ = std::fs::File::open(&dir).and_then(|f| f.sync_all());
    }

    /// Validate a vault-relative path, returning a cleaned relative path.
    ///
    /// Rejects `..`, absolute paths, Windows prefixes, and the empty/root path.
    /// `.` components are dropped. This is defense-in-depth and clean error
    /// reporting; `cap-std` is the kernel backstop for live symlink escape.
    pub fn validate_rel(rel: &str) -> Result<String> {
        // Segments are joined with '/' on every platform (a `PathBuf` would join with '\\' on Windows).
        let mut clean: Vec<&str> = Vec::new();
        for comp in Path::new(rel).components() {
            match comp {
                Component::Normal(seg) => {
                    // Reject an over-long component up front, so it fails as a
                    // clean validation error instead of a raw ENAMETOOLONG at
                    // commit time. 255 bytes is the common filesystem limit.
                    if seg.len() > MAX_PATH_COMPONENT_BYTES {
                        return Err(Error::new(
                            Code::Suffix,
                            format!(
                                "path component exceeds {MAX_PATH_COMPONENT_BYTES} bytes: {rel}"
                            ),
                        ));
                    }
                    clean.push(
                        seg.to_str()
                            .ok_or_else(|| Error::traversal(format!("non-UTF-8 path: {rel}")))?,
                    );
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    return Err(Error::traversal(format!("path contains '..': {rel}")));
                }
                Component::RootDir => {
                    return Err(Error::traversal(format!(
                        "absolute path not allowed: {rel}"
                    )));
                }
                Component::Prefix(_) => {
                    return Err(Error::traversal(format!("path prefix not allowed: {rel}")));
                }
            }
        }
        let clean = clean.join("/");
        if clean.is_empty() {
            return Err(Error::traversal(
                "path resolves to the vault root".to_string(),
            ));
        }
        Ok(clean)
    }

    /// Whether `rel` targets a protected directory — the server's internal
    /// state (`.editant/`) or the git metadata (`.git/`) — which agent-facing
    /// note operations must not touch.
    #[must_use]
    pub fn is_internal_path(rel: &str) -> bool {
        match Self::validate_rel(rel) {
            Ok(clean) => clean
                .split('/')
                .next()
                .is_some_and(Self::names_protected_dir),
            Err(_) => false,
        }
    }

    /// Whether `rel` is off-limits to note operations: a protected directory
    /// by name, or reached through a symlink.
    pub(crate) fn is_protected(&self, rel: &str) -> bool {
        Self::is_internal_path(rel) || self.links_into_protected(rel)
    }

    /// Whether following the symlinks in `rel` leads into a protected
    /// directory, whatever the link is called. A chain that cannot be followed
    /// counts as one. A path through no link is false unless a protected
    /// directory is itself a link and `rel` names its target.
    pub(crate) fn links_into_protected(&self, rel: &str) -> bool {
        let Ok(clean) = Self::validate_rel(rel) else {
            return false;
        };
        let Some((real, followed)) = self.follow_links(&clean) else {
            return true;
        };
        if followed && real.first().is_some_and(|n| Self::names_protected_dir(n)) {
            return true;
        }
        // `.git` or `.editant` may be a link to a directory under another name.
        PROTECTED_DIRS.iter().any(|dir| {
            let aliased = self
                .root
                .symlink_metadata(dir)
                .is_ok_and(|m| m.file_type().is_symlink());
            aliased
                && self.follow_links(dir).is_none_or(|(target, _)| {
                    !target.is_empty()
                        && real.len() >= target.len()
                        && real
                            .iter()
                            .zip(&target)
                            .all(|(a, b)| a.eq_ignore_ascii_case(b))
                })
        })
    }

    /// The components `clean` really names once every existing symlink on the
    /// way (dangling ones included) is followed, and whether there was one.
    /// `None` for an unreadable link or too long a chain. A target that leaves
    /// the vault ends the walk: `cap-std` refuses to follow it.
    fn follow_links(&self, clean: &str) -> Option<(Vec<String>, bool)> {
        const MAX_LINKS: usize = 40;
        let mut todo: Vec<String> = clean.split('/').rev().map(String::from).collect();
        let mut real: Vec<String> = Vec::new();
        let mut links = 0;
        while let Some(seg) = todo.pop() {
            match seg.as_str() {
                "." => continue,
                ".." => {
                    if real.pop().is_none() {
                        break;
                    }
                    continue;
                }
                _ => {}
            }
            real.push(seg);
            let path = real.join("/");
            let is_link = self
                .root
                .symlink_metadata(&path)
                .is_ok_and(|m| m.file_type().is_symlink());
            if !is_link {
                continue;
            }
            links += 1;
            if links > MAX_LINKS {
                return None;
            }
            let target = self.root.read_link_contents(&path).ok()?;
            real.pop();
            let mut parts = Vec::new();
            for comp in target.components() {
                match comp {
                    Component::Normal(s) => parts.push(s.to_str()?.to_string()),
                    Component::CurDir => {}
                    Component::ParentDir => parts.push("..".to_string()),
                    Component::RootDir | Component::Prefix(_) => return Some((real, true)),
                }
            }
            todo.extend(parts.into_iter().rev());
        }
        Some((real, links > 0))
    }

    /// Whether the top-level name `first` can open a protected directory. The
    /// filesystem may accept more spellings than the one on disk: another
    /// case, an NTFS stream suffix (`:...`), trailing dots or spaces, and on
    /// Windows an 8.3 short name (`GIT~1`). Short names are refused by shape,
    /// since which one a directory got depends on the volume.
    fn names_protected_dir(first: &str) -> bool {
        let name = first.split(':').next().unwrap_or(first);
        let name = name.trim_end_matches(['.', ' ']);
        let short_name = cfg!(windows)
            && name.len() <= 8
            && name.split_once('~').is_some_and(|(base, n)| {
                !base.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
            });
        short_name || PROTECTED_DIRS.iter().any(|d| name.eq_ignore_ascii_case(d))
    }

    /// [`Code::Traversal`] when a symlink leads `rel` into a protected directory.
    pub(crate) fn refuse_link_into_protected(&self, rel: &str) -> Result<()> {
        if self.links_into_protected(rel) {
            return Err(Error::traversal(format!(
                "cannot target a protected directory: {rel}"
            )));
        }
        Ok(())
    }

    /// Whether `rel` names a Markdown note.
    ///
    /// The vault holds nothing else, and this is the spelling that decides it:
    /// the listing walk shows exactly these, so a file written past this rule
    /// would be readable by path and invisible to every walk — writable,
    /// fetchable, and dropped by any round trip through a listing.
    #[must_use]
    pub fn is_note_path(rel: &str) -> bool {
        rel.ends_with(".md")
    }

    /// Validate an agent-supplied note path: traversal-safe, a Markdown note,
    /// and not inside a protected directory (`.editant/`, `.git/`).
    pub fn validate_note_rel(rel: &str) -> Result<String> {
        let clean = Self::validate_rel(rel)?;
        if Self::is_internal_path(&clean) {
            return Err(Error::traversal(format!(
                "cannot target a protected directory: {rel}"
            )));
        }
        if !Self::is_note_path(&clean) {
            return Err(Error::new(
                Code::Suffix,
                format!("not a Markdown note (only .md files): {rel}"),
            ));
        }
        Ok(clean)
    }

    /// Resolve a validated relative path against the on-disk tree, comparing
    /// path components after Unicode NFC normalization — so an NFC-spelled path
    /// finds a note a macOS client synced in NFD ([tool_spec §4]). An exact
    /// byte match always wins. Returns the on-disk spelling.
    ///
    /// A component with no match is one being created, and it is composed
    /// rather than kept as given: a client filesystem hands over whichever
    /// spelling it holds, and storing both leaves the vault with two names for
    /// one note that git and every listing treat as two files.
    pub fn resolve_rel(&self, rel: &str) -> Result<String> {
        let clean = Self::validate_rel(rel)?;
        if self.root.exists(&clean) {
            return Ok(clean);
        }
        let mut resolved = String::new();
        for seg in clean.split('/') {
            let exact = if resolved.is_empty() {
                seg.to_string()
            } else {
                format!("{resolved}/{seg}")
            };
            if self.root.exists(&exact) {
                resolved = exact;
                continue;
            }
            let entries = if resolved.is_empty() {
                self.root.entries()
            } else {
                self.root.read_dir(&resolved)
            };
            let target = nfc(seg);
            let matched = entries.ok().and_then(|es| {
                let mut names: Vec<String> = es
                    .flatten()
                    .filter_map(|e| e.file_name().to_str().map(String::from))
                    .filter(|n| nfc(n) == target)
                    .collect();
                names.sort();
                names.into_iter().next()
            });
            resolved = match matched {
                Some(name) if resolved.is_empty() => name,
                Some(name) => format!("{resolved}/{name}"),
                None if resolved.is_empty() => target.into_owned(),
                None => format!("{resolved}/{target}"),
            };
        }
        Ok(resolved)
    }

    /// Whether a note or directory exists at `rel`.
    pub fn exists(&self, rel: &str) -> Result<bool> {
        let clean = self.resolve_rel(rel)?;
        Ok(!self.links_into_protected(&clean) && self.root.exists(clean))
    }

    /// Whether `rel` exists and is a directory.
    pub fn is_dir(&self, rel: &str) -> Result<bool> {
        let clean = self.resolve_rel(rel)?;
        if self.links_into_protected(&clean) {
            return Ok(false);
        }
        Ok(self
            .root
            .metadata(clean)
            .map(|m| m.is_dir())
            .unwrap_or(false))
    }

    /// Remove `rel` if it is an empty directory; returns whether it was
    /// removed. Delegates to `remove_dir`, which refuses a non-empty
    /// directory — so this can never delete content. The vault root and the
    /// internal state directory are refused. Best-effort by design (for
    /// post-batch pruning): any failure just reports `false`.
    pub fn remove_empty_dir(&self, rel: &str) -> bool {
        if self.read_only {
            return false;
        }
        let rel = rel.strip_suffix('/').unwrap_or(rel);
        let Ok(clean) = self.resolve_rel(rel) else {
            return false;
        };
        if clean.is_empty() || self.is_protected(&clean) {
            return false;
        }
        self.root.remove_dir(&clean).is_ok()
    }

    /// Read a note's raw text (as stored on disk, UTF-8). The internal state
    /// directory is hidden, and a file that is not a note is not one to read —
    /// either reports the note as absent.
    pub fn read_note(&self, rel: &str) -> Result<String> {
        let clean = self.resolve_rel(rel)?;
        if Self::is_internal_path(rel) || self.is_protected(&clean) || !Self::is_note_path(&clean) {
            return Err(Error::not_found(format!("note not found: {rel}")));
        }
        self.root
            .read_to_string(&clean)
            .map_err(|e| match e.kind() {
                // A directory (or a path routed through one, `a.md/`) holds no
                // note; the errno behind that is the server's business.
                std::io::ErrorKind::NotFound
                | std::io::ErrorKind::IsADirectory
                | std::io::ErrorKind::NotADirectory => {
                    Error::not_found(format!("note not found: {rel}"))
                }
                // Written by another client and synced in; this vault's own
                // writes refuse such bytes at the door.
                std::io::ErrorKind::InvalidData => Error::new(
                    Code::Encoding,
                    format!("note {rel} is not valid UTF-8 text"),
                ),
                // Windows reports a directory read as "access denied"; it is the same answer.
                _ if self.root.is_dir(&clean) => Error::not_found(format!("note not found: {rel}")),
                _ => Error::io(format!("read {rel}: {e}")),
            })
    }

    /// Atomically write `bytes` to `rel`, creating parent directories as needed.
    ///
    /// Writes to a temp file in the target's parent directory, fsyncs it, then
    /// renames it over the target — so a reader sees the old or the complete new
    /// file, never a torn one.
    pub fn write_atomic(&self, rel: &str, bytes: &[u8]) -> Result<()> {
        self.ensure_writable()?;
        // A trailing '/' denotes a directory (suffix convention); silently
        // stripping it would write a file where the caller expected a directory.
        if rel.ends_with('/') {
            return Err(Error::new(
                Code::Suffix,
                format!("a note path must not end with '/': {rel}"),
            ));
        }
        self.write_resolved(&self.resolve_rel(rel)?, bytes)
    }

    /// [`Self::write_atomic`] for a path already in its on-disk spelling.
    /// Resolving again would respell it when the file is momentarily absent,
    /// as it is between a transaction's backup and its write.
    pub(crate) fn write_resolved(&self, rel: &str, bytes: &[u8]) -> Result<()> {
        let clean = rel;
        // By link only: the vault's own journal is written through here.
        self.refuse_link_into_protected(clean)?;
        let clean_path = Path::new(clean);
        let name = clean_path
            .file_name()
            .ok_or_else(|| Error::traversal(format!("path has no file name: {rel}")))?;
        let parent = clean_path.parent().filter(|p| !p.as_os_str().is_empty());

        let owned_parent = match parent {
            Some(p) => {
                self.root.create_dir_all(p).map_err(|e| {
                    // create_dir_all only reports these when an existing entry
                    // on the way is a file, not a directory.
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::AlreadyExists | std::io::ErrorKind::NotADirectory
                    ) {
                        Error::conflict(format!(
                            "a parent of {rel} is occupied by a note, not a directory"
                        ))
                    } else {
                        Error::io(format!("mkdir {}: {e}", p.display()))
                    }
                })?;
                Some(
                    self.root
                        .open_dir(p)
                        .map_err(|e| Error::io(format!("open dir {}: {e}", p.display())))?,
                )
            }
            None => None,
        };
        let parent_dir = owned_parent.as_ref().unwrap_or(&self.root);

        let mut tmp = TempFile::new(parent_dir)
            .map_err(|e| Error::io(format!("create temp for {rel}: {e}")))?;
        tmp.write_all(bytes)
            .map_err(|e| Error::io(format!("write temp for {rel}: {e}")))?;
        tmp.as_file()
            .sync_all()
            .map_err(|e| Error::io(format!("fsync temp for {rel}: {e}")))?;
        tmp.replace(name)
            .map_err(|e| Error::io(format!("commit {rel}: {e}")))?;
        self.fsync_parent(clean);
        Ok(())
    }

    /// Acquire the exclusive cross-process vault lock (an OS lock on
    /// `.editant/lock`), blocking until available; released on drop.
    ///
    /// Held around every transaction commit and every git operation
    /// ([ADR-0016](../../../docs/adr/0016-git-sync-integration.md)). External
    /// tools that mutate the vault (e.g. `flock <vault>/.editant/lock git pull`)
    /// take the same lock, so a checkout can never interleave with a
    /// transaction.
    pub fn exclusive_lock(&self) -> Result<VaultLock> {
        self.root
            .create_dir_all(INTERNAL_DIR)
            .map_err(|e| Error::io(format!("create {INTERNAL_DIR}: {e}")))?;
        let mut opts = cap_std::fs::OpenOptions::new();
        opts.create(true).write(true).read(true);
        let file = self
            .root
            .open_with(LOCK_FILE, &opts)
            .map_err(|e| Error::io(format!("open {LOCK_FILE}: {e}")))?
            .into_std();
        file.lock()
            .map_err(|e| Error::io(format!("lock {LOCK_FILE}: {e}")))?;
        Ok(VaultLock { _file: file })
    }

    /// Create `.analysant/ledger.lock` exclusively (AnalysAnt ledger-writer rule 4), or refuse at once.
    ///
    /// Taken after the vault lock, always in that order. It never waits: if the file exists, another writer
    /// holds the ledger or a crashed writer left it, and the answer is a [`Code::Conflict`] naming the file.
    /// A stale lock is never deleted automatically; whoever sees the message removes it once no writer runs.
    pub fn ledger_lock(&self) -> Result<LedgerLock> {
        let mut opts = cap_std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        match self
            .root
            .open_with(crate::ledger_write::LEDGER_LOCK_PATH, &opts)
        {
            Ok(_) => Ok(LedgerLock {
                dir: self
                    .root
                    .try_clone()
                    .map_err(|e| Error::io(format!("ledger lock: {e}")))?,
            }),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(Error::conflict(format!(
                    "{} exists: another writer holds the ledger, or a crashed writer left it; refusing (it is never removed automatically: delete it once no writer is running)",
                    crate::ledger_write::LEDGER_LOCK_PATH
                )))
            }
            Err(e) => Err(Error::io(format!(
                "create {}: {e}",
                crate::ledger_write::LEDGER_LOCK_PATH
            ))),
        }
    }

    /// Create a new note, refusing to overwrite an existing target unless
    /// `overwrite` is set. A pre-existing symlink (even dangling) counts as
    /// occupied and is refused.
    pub fn create_note(&self, rel: &str, bytes: &[u8], overwrite: bool) -> Result<()> {
        Self::validate_note_rel(rel)?;
        // A note is UTF-8 text by the vault's law. Refused at the write, or a
        // byte-level client could land a note this vault can neither read nor
        // replace afterwards.
        if let Err(e) = std::str::from_utf8(bytes) {
            return Err(Error::new(
                Code::Encoding,
                format!(
                    "a note is UTF-8 text; this body is not, from byte {}",
                    e.valid_up_to()
                ),
            ));
        }
        let clean = self.resolve_rel(rel)?;
        self.refuse_link_into_protected(&clean)?;
        if !overwrite && self.root.symlink_metadata(&clean).is_ok() {
            return Err(Error::conflict(format!("note already exists: {rel}")));
        }
        self.write_atomic(rel, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Code;

    fn temp_vault() -> (tempfile::TempDir, Vault) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        (dir, vault)
    }

    #[test]
    fn a_file_that_is_not_a_note_does_not_read_as_one() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        std::fs::create_dir(dir.path().join(".obsidian")).unwrap();
        std::fs::write(dir.path().join(".obsidian/app.json"), b"{}").unwrap();

        let err = vault.read_note(".obsidian/app.json").unwrap_err();

        assert_eq!(err.code, Code::NotFound);
    }

    #[test]
    fn a_read_only_vault_refuses_every_write_and_still_reads() {
        let dir = tempfile::tempdir().unwrap();
        Vault::open(dir.path())
            .unwrap()
            .write_atomic("a.md", b"# A\n")
            .unwrap();
        std::fs::create_dir(dir.path().join("empty")).unwrap();

        let vault = Vault::open_read_only(dir.path()).unwrap();
        assert!(vault.is_read_only());
        assert_eq!(vault.read_note("a.md").unwrap(), "# A\n");

        let refusals = [
            vault.write_atomic("a.md", b"x").unwrap_err(),
            vault.create_note("b.md", b"x", false).unwrap_err(),
            vault
                .commit_batch(&[crate::transaction::Op::Delete {
                    path: "a.md".into(),
                }])
                .unwrap_err(),
        ];
        for err in refusals {
            assert_eq!(err.code, Code::ReadOnly, "got: {err}");
        }
        assert!(!vault.remove_empty_dir("empty"));

        assert_eq!(std::fs::read(dir.path().join("a.md")).unwrap(), b"# A\n");
        assert!(!dir.path().join("b.md").exists());
        assert!(dir.path().join("empty").is_dir());
        assert!(
            !dir.path().join(INTERNAL_DIR).exists(),
            "a refused batch must not even take the vault lock"
        );
    }

    #[test]
    fn open_rejects_missing_root() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("does-not-exist");
        assert!(Vault::open(&missing).is_err());
    }

    #[test]
    fn a_note_body_must_be_utf8_and_a_refused_one_leaves_nothing() {
        let (_dir, vault) = temp_vault();
        let err = vault.create_note("a.md", &[0xff, 0xfe], true).unwrap_err();
        assert_eq!(err.code, Code::Encoding);
        assert!(
            !vault.exists("a.md").unwrap(),
            "a refused body must not land"
        );
    }

    #[test]
    fn foreign_invalid_bytes_read_as_encoding_not_raw_io() {
        // Another client can sync such a file in; this vault never writes one.
        let (dir, vault) = temp_vault();
        std::fs::write(dir.path().join("legacy.md"), [0xffu8, 0xfe]).unwrap();
        let err = vault.read_note("legacy.md").unwrap_err();
        assert_eq!(err.code, Code::Encoding);
        assert!(
            !err.message.contains("stream did not contain"),
            "the io layer's words are not an answer: {}",
            err.message
        );
    }

    // --- traversal corpus ---------------------------------------------------

    #[test]
    fn validate_rejects_parent_dir() {
        for p in ["..", "../x.md", "a/../../b.md", "a/../b.md"] {
            let e = Vault::validate_rel(p).unwrap_err();
            assert_eq!(e.code, Code::Traversal, "expected traversal for {p}");
        }
    }

    #[test]
    fn validate_rejects_absolute() {
        for p in ["/etc/passwd", "/a.md"] {
            assert_eq!(Vault::validate_rel(p).unwrap_err().code, Code::Traversal);
        }
    }

    #[test]
    fn validate_rejects_empty_and_dot_only() {
        for p in ["", ".", "./", "./."] {
            assert_eq!(
                Vault::validate_rel(p).unwrap_err().code,
                Code::Traversal,
                "expected traversal for {p:?}"
            );
        }
    }

    #[test]
    fn validate_rejects_over_long_component() {
        let long = format!("{}.md", "a".repeat(300));
        let e = Vault::validate_rel(&long).unwrap_err();
        assert_eq!(e.code, Code::Suffix);
        // A component at exactly the limit is accepted.
        let ok = format!("{}.md", "a".repeat(MAX_PATH_COMPONENT_BYTES - 3));
        assert!(Vault::validate_rel(&ok).is_ok());
        // The limit is per-component, not per-path: many short segments pass.
        let deep = (0..300)
            .map(|i| format!("d{i}"))
            .collect::<Vec<_>>()
            .join("/")
            + "/n.md";
        assert!(Vault::validate_rel(&deep).is_ok());
    }

    #[test]
    fn validate_rel_treats_a_windows_path_like_a_unix_one() {
        assert_eq!(Vault::validate_rel("a/b/c.md").unwrap(), "a/b/c.md");
        #[cfg(windows)]
        assert_eq!(Vault::validate_rel("a\\b\\c.md").unwrap(), "a/b/c.md");
        assert!(!Vault::validate_rel("./a/./b.md").unwrap().contains('\\'));
    }

    #[test]
    fn validate_accepts_clean_paths_and_drops_curdir() {
        assert_eq!(Vault::validate_rel("a.md").unwrap(), "a.md");
        assert_eq!(
            Vault::validate_rel("daily/2026-06-25.md").unwrap(),
            "daily/2026-06-25.md"
        );
        assert_eq!(Vault::validate_rel("./a.md").unwrap(), "a.md");
        assert_eq!(Vault::validate_rel("a/./b.md").unwrap(), "a/b.md");
    }

    // --- symlink escape (cap-std kernel jail) -------------------------------

    #[cfg(unix)]
    #[test]
    fn read_through_symlinked_dir_to_outside_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), b"TOP SECRET").unwrap();
        let (vdir, vault) = temp_vault();
        // A symlink inside the vault pointing at the outside directory.
        std::os::unix::fs::symlink(outside.path(), vdir.path().join("escape")).unwrap();
        let got = vault.read_note("escape/secret.txt");
        assert!(
            got.is_err(),
            "cap-std must refuse to traverse the escaping symlink"
        );
        assert_ne!(got.ok(), Some("TOP SECRET".to_string()));
    }

    #[cfg(unix)]
    #[test]
    fn read_through_symlinked_file_to_outside_is_refused() {
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, b"TOP SECRET").unwrap();
        let (vdir, vault) = temp_vault();
        std::os::unix::fs::symlink(&secret, vdir.path().join("escape.md")).unwrap();
        assert!(vault.read_note("escape.md").is_err());
    }

    #[test]
    fn write_through_traversal_path_is_refused() {
        let (_v, vault) = temp_vault();
        assert_eq!(
            vault.write_atomic("../escape.md", b"x").unwrap_err().code,
            Code::Traversal
        );
    }

    // --- atomic write -------------------------------------------------------

    #[test]
    fn write_then_read_roundtrips() {
        let (_v, vault) = temp_vault();
        vault.write_atomic("a.md", b"hello").unwrap();
        assert_eq!(vault.read_note("a.md").unwrap(), "hello");
    }

    #[test]
    fn write_auto_creates_parent_dirs() {
        let (_v, vault) = temp_vault();
        vault.write_atomic("daily/2026/x.md", b"deep").unwrap();
        assert_eq!(vault.read_note("daily/2026/x.md").unwrap(), "deep");
    }

    #[test]
    fn write_overwrites_atomically() {
        let (_v, vault) = temp_vault();
        vault.write_atomic("a.md", b"first").unwrap();
        vault.write_atomic("a.md", b"second").unwrap();
        assert_eq!(vault.read_note("a.md").unwrap(), "second");
    }

    #[cfg(unix)]
    #[test]
    fn written_file_is_readable_and_writable() {
        use std::os::unix::fs::PermissionsExt;
        let (vdir, vault) = temp_vault();
        vault.write_atomic("a.md", b"x").unwrap();
        let mode = std::fs::metadata(vdir.path().join("a.md"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_ne!(
            mode & 0o200,
            0,
            "owner-write bit must be set (mode {mode:o})"
        );
        assert_ne!(
            mode & 0o400,
            0,
            "owner-read bit must be set (mode {mode:o})"
        );
    }

    // --- create guard -------------------------------------------------------

    #[test]
    fn a_created_note_is_stored_in_one_spelling() {
        use unicode_normalization::UnicodeNormalization;

        // Derived rather than transcribed, so the fixture cannot encode a
        // mistake about what "decomposed" means.
        let (_v, vault) = temp_vault();
        let decomposed: String = "노트.md".nfd().collect();
        assert_ne!(decomposed, "노트.md", "the fixture must actually differ");

        vault.create_note(&decomposed, b"content", false).unwrap();

        let names: Vec<String> = std::fs::read_dir(vault.root_path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.contains(&"노트.md".to_string()),
            "a client filesystem hands over whichever spelling it holds; storing \
             both leaves the vault with two names for one note, which git and \
             every listing treat as two files. got {names:?}"
        );
    }

    #[test]
    fn the_vault_takes_only_markdown() {
        let (_v, vault) = temp_vault();

        let error = vault
            .create_note("script.sh", b"echo hi", false)
            .unwrap_err();

        assert_eq!(
            error.code,
            Code::Suffix,
            "the listing walk shows only .md, so anything else written here is \
             a file that is readable by path and invisible to every walk"
        );
        assert!(vault.create_note("note.md", b"# ok", false).is_ok());
    }

    #[test]
    fn nfc_path_resolves_nfd_stored_note() {
        // A note synced from macOS is stored with NFD bytes; an agent-supplied
        // NFC path must still find it (tool_spec §4: NFC-normalized comparison).
        // Placed straight on disk, because that is how such a name arrives —
        // writing it through the vault would compose it, which is the point of
        // `a_created_note_is_stored_in_one_spelling`.
        let (_v, vault) = temp_vault();
        let nfd = "\u{110b}\u{1161}/\u{1102}\u{1169}\u{1110}\u{1173}.md"; // 아/노트.md in NFD
        let nfc_path = "아/노트.md";
        assert_ne!(nfd, nfc_path);
        let on_disk = vault.root_path().join(nfd);
        std::fs::create_dir_all(on_disk.parent().unwrap()).unwrap();
        std::fs::write(&on_disk, b"content").unwrap();

        assert!(vault.exists(nfc_path).unwrap());
        assert_eq!(vault.read_note(nfc_path).unwrap(), "content");
        // The resolved spelling is the on-disk (NFD) one.
        assert_eq!(vault.resolve_rel(nfc_path).unwrap(), nfd);
        // Creating the NFC twin is a conflict, not a visually-identical duplicate.
        let e = vault.create_note(nfc_path, b"twin", false).unwrap_err();
        assert_eq!(e.code, Code::Conflict);
        // Writing through the NFC path edits the NFD file in place.
        vault.write_atomic(nfc_path, b"updated").unwrap();
        assert_eq!(vault.read_note(nfd).unwrap(), "updated");
    }

    #[test]
    fn commit_batch_resolves_nfc_paths() {
        let (_v, vault) = temp_vault();
        let nfd = "\u{1102}\u{1169}\u{1110}\u{1173}.md"; // 노트.md in NFD
        // Placed as an external sync would, since the vault composes what it creates.
        std::fs::write(vault.root_path().join(nfd), b"x").unwrap();
        let outcomes = vault
            .commit_batch(&[crate::Op::Delete {
                path: "노트.md".to_string(),
            }])
            .unwrap();
        assert!(
            matches!(&outcomes.outcomes[0], crate::OpOutcome::Deleted { path, .. } if path == nfd)
        );
        assert!(!vault.exists(nfd).unwrap());
    }

    #[test]
    fn create_under_a_note_occupied_parent_is_a_conflict() {
        let (_v, vault) = temp_vault();
        vault.create_note("a.md", b"x", false).unwrap();
        for p in ["a.md/child.md", "a.md/deep/child.md"] {
            let e = vault.create_note(p, b"y", false).unwrap_err();
            assert_eq!(e.code, Code::Conflict, "expected CONFLICT for {p:?}: {e}");
        }
    }

    #[test]
    fn create_rejects_directory_suffix_path() {
        // `new/dir/` must not silently become a regular file named `dir`.
        let (_v, vault) = temp_vault();
        for p in ["new/dir/", "top/"] {
            let e = vault.create_note(p, b"x", false).unwrap_err();
            assert_eq!(e.code, Code::Suffix, "expected SUFFIX for {p:?}");
            assert!(
                !vault.exists(p).unwrap(),
                "nothing must be created for {p:?}"
            );
        }
    }

    #[test]
    fn create_refuses_existing_without_overwrite() {
        let (_v, vault) = temp_vault();
        vault.create_note("a.md", b"first", false).unwrap();
        let e = vault.create_note("a.md", b"second", false).unwrap_err();
        assert_eq!(e.code, Code::Conflict);
        assert_eq!(vault.read_note("a.md").unwrap(), "first");
    }

    #[test]
    fn create_overwrites_when_flagged() {
        let (_v, vault) = temp_vault();
        vault.create_note("a.md", b"first", false).unwrap();
        vault.create_note("a.md", b"second", true).unwrap();
        assert_eq!(vault.read_note("a.md").unwrap(), "second");
    }

    // --- internal state isolation -------------------------------------------

    #[test]
    fn internal_paths_are_recognized() {
        assert!(Vault::is_internal_path(".editant"));
        assert!(Vault::is_internal_path(".editant/journal/x.json"));
        assert!(Vault::is_internal_path("./.editant/trash/a.md"));
        assert!(!Vault::is_internal_path("notes/.editant.md"));
        assert!(!Vault::is_internal_path("a.md"));
        // .git/ is protected like .editant/ (ADR-0016); look-alikes are not.
        assert!(Vault::is_internal_path(".git"));
        assert!(Vault::is_internal_path(".git/config"));
        assert!(Vault::is_internal_path("./.git/hooks/pre-commit.md"));
        assert!(!Vault::is_internal_path(".gitignore"));
        assert!(!Vault::is_internal_path("notes/.git.md"));
    }

    #[test]
    fn read_hides_internal_state() {
        let (_v, vault) = temp_vault();
        vault.write_atomic("a.md", b"x").unwrap();
        // Provoke a real .editant/ via a committed delete, then a backup write.
        vault
            .commit_batch(&[crate::Op::Delete {
                path: "a.md".into(),
            }])
            .unwrap();
        let e = vault.read_note(".editant/trash/a.md").unwrap_err();
        assert_eq!(e.code, Code::NotFound);
    }

    #[test]
    fn nested_paths_keep_forward_slashes() {
        assert_eq!(Vault::validate_rel("a/./b/c.md").unwrap(), "a/b/c.md");
        assert!(Vault::is_internal_path(".git/hooks/x"));
        assert!(Vault::validate_note_rel(".editant/trash/x.md").is_err());
    }

    #[test]
    fn other_spellings_of_protected_dirs_are_refused() {
        let (vdir, vault) = temp_vault();
        let mut dirs = vec![".GIT", ".Git", ".git::$INDEX_ALLOCATION", ".EDITANT"];
        if cfg!(windows) {
            dirs.extend(["GIT~1", "EDITAN~1"]);
        }
        for real in [".git", ".editant"] {
            std::fs::create_dir_all(vdir.path().join(real)).unwrap();
            std::fs::write(vdir.path().join(real).join("n.md"), b"x").unwrap();
        }
        for dir in dirs {
            let path = format!("{dir}/n.md");
            let e = vault
                .create_note(&format!("{dir}/c.md"), b"x", false)
                .unwrap_err();
            assert_eq!(e.code, Code::Traversal, "{dir}");
            assert_eq!(vault.read_note(&path).unwrap_err().code, Code::NotFound);
            let e = vault
                .commit_batch(&[crate::Op::Delete { path }])
                .unwrap_err();
            assert_eq!(e.code, Code::Traversal, "{dir}");
        }
        for real in [".git", ".editant"] {
            assert!(vdir.path().join(real).join("n.md").exists());
            assert!(!vdir.path().join(real).join("c.md").exists());
        }
        assert!(!Vault::is_internal_path(".gitignore"));
        assert!(!Vault::is_internal_path("meeting notes ~ 2026/a.md"));
    }

    #[test]
    fn create_refuses_internal_path() {
        let (_v, vault) = temp_vault();
        let e = vault
            .create_note(".editant/journal/evil.md", b"x", false)
            .unwrap_err();
        assert_eq!(e.code, Code::Traversal);
    }

    #[test]
    fn git_dir_is_write_protected_and_hidden() {
        let (vdir, vault) = temp_vault();
        std::fs::create_dir_all(vdir.path().join(".git")).unwrap();
        std::fs::write(vdir.path().join(".git/HEAD"), b"ref: refs/heads/main\n").unwrap();
        // No creation, no transaction op, no read inside .git/.
        let e = vault.create_note(".git/evil.md", b"x", false).unwrap_err();
        assert_eq!(e.code, Code::Traversal);
        let e = vault
            .commit_batch(&[crate::Op::Delete {
                path: ".git/HEAD".into(),
            }])
            .unwrap_err();
        assert_eq!(e.code, Code::Traversal);
        let e = vault.read_note(".git/HEAD").unwrap_err();
        assert_eq!(e.code, Code::NotFound);
    }

    #[test]
    fn symlinks_into_protected_dirs_are_refused() {
        #[cfg(unix)]
        use std::os::unix::fs::{symlink as link_dir, symlink as link_file};
        #[cfg(windows)]
        use std::os::windows::fs::{symlink_dir as link_dir, symlink_file as link_file};

        let (vdir, vault) = temp_vault();
        let root = vdir.path();
        for dir in [".git", ".editant", "plain", "sub"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("n.md"), b"x").unwrap();
        }
        link_dir("plain", root.join("toplain")).unwrap();
        link_dir(".git", root.join("togit")).unwrap();
        link_dir(".editant", root.join("tostate")).unwrap();
        link_dir("togit", root.join("chain")).unwrap();
        link_dir(".GIT", root.join("upper")).unwrap();
        link_dir(".", root.join("here")).unwrap();
        link_dir("..", root.join("sub").join("up")).unwrap();
        link_dir(".git/new", root.join("dangling")).unwrap();
        link_file(".git/n.md", root.join("file.md")).unwrap();

        // Control: a link to an ordinary directory works.
        assert_eq!(vault.read_note("toplain/n.md").unwrap(), "x");
        vault.create_note("toplain/c.md", b"x", false).unwrap();
        assert!(vault.is_dir("toplain").unwrap());

        for path in [
            "togit/n.md",
            "tostate/n.md",
            "chain/n.md",
            "upper/n.md",
            "here/.git/n.md",
            "here/togit/n.md",
            "sub/up/.git/n.md",
            "dangling/n.md",
            "file.md",
        ] {
            let read = vault.read_note(path).unwrap_err();
            assert_eq!(read.code, Code::NotFound, "{path}");
            for e in [
                vault.create_note(path, b"y", true).unwrap_err(),
                vault.write_atomic(path, b"y").unwrap_err(),
                vault
                    .commit_batch(&[crate::Op::Delete { path: path.into() }])
                    .unwrap_err(),
                vault
                    .commit_batch(&[crate::Op::Move {
                        from: "sub/n.md".into(),
                        to: path.into(),
                    }])
                    .unwrap_err(),
                vault
                    .commit_batch(&[crate::Op::Move {
                        from: path.into(),
                        to: "out.md".into(),
                    }])
                    .unwrap_err(),
            ] {
                assert_eq!(e.code, Code::Traversal, "{path}: {e}");
            }
            assert!(!vault.exists(path).unwrap(), "{path}");
        }
        for dir in ["togit", "tostate", "chain"] {
            assert!(!vault.is_dir(dir).unwrap(), "{dir}");
            assert!(
                vault
                    .list_entries(dir, true, None, true)
                    .unwrap()
                    .is_empty()
            );
        }
        assert!(!vault.remove_empty_dir("togit/n.md"));
        for dir in [".git", ".editant"] {
            assert_eq!(std::fs::read(root.join(dir).join("n.md")).unwrap(), b"x");
        }
        assert!(!root.join(".git/new").exists());
    }

    #[test]
    fn the_target_of_a_linked_git_dir_is_protected_too() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as link_dir;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_dir as link_dir;

        let (vdir, vault) = temp_vault();
        std::fs::create_dir_all(vdir.path().join("meta")).unwrap();
        std::fs::write(vdir.path().join("meta/n.md"), b"x").unwrap();
        link_dir("meta", vdir.path().join(".git")).unwrap();

        assert_eq!(
            vault.read_note("meta/n.md").unwrap_err().code,
            Code::NotFound
        );
        let e = vault.create_note("meta/c.md", b"x", false).unwrap_err();
        assert_eq!(e.code, Code::Traversal);
        assert!(vault.list_entries("", true, None, true).unwrap().is_empty());
    }

    // --- cross-process lock --------------------------------------------------

    #[test]
    fn exclusive_lock_excludes_other_holders_until_dropped() {
        let (vdir, vault) = temp_vault();
        let guard = vault.exclusive_lock().unwrap();
        // A second handle on the lock file (as an external tool would open it)
        // cannot take the lock while the guard lives.
        let other = std::fs::File::open(vdir.path().join(".editant/lock")).unwrap();
        assert!(other.try_lock().is_err(), "lock must be held");
        drop(guard);
        assert!(other.try_lock().is_ok(), "lock must be released on drop");
    }

    #[cfg(unix)]
    #[test]
    fn create_refuses_dangling_symlink_target() {
        let (vdir, vault) = temp_vault();
        // A dangling symlink occupies the name even though its target is absent.
        std::os::unix::fs::symlink("nowhere", vdir.path().join("dead.md")).unwrap();
        let e = vault.create_note("dead.md", b"x", false).unwrap_err();
        assert_eq!(e.code, Code::Conflict);
    }

    // --- cargo-mutants survivors, pinned (docs/MUTATION-RECORD.md) -----------

    #[test]
    fn a_vault_knows_whether_it_was_opened_read_only() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!Vault::open(dir.path()).unwrap().is_read_only());
        assert!(Vault::open_read_only(dir.path()).unwrap().is_read_only());
    }

    #[test]
    fn a_path_through_no_link_is_not_a_link_into_a_protected_directory() {
        let (_vdir, vault) = temp_vault();
        assert!(!vault.links_into_protected(".git/x.md"));
        assert!(!vault.links_into_protected("notes/a.md"));
    }

    #[test]
    fn a_linked_git_dir_protects_only_its_target() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as link_dir;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_dir as link_dir;

        let (vdir, vault) = temp_vault();
        let root = vdir.path();
        std::fs::create_dir_all(root.join("meta")).unwrap();
        std::fs::create_dir_all(root.join("other/deep")).unwrap();
        link_dir("meta", root.join(".git")).unwrap();

        assert!(vault.links_into_protected("meta/n.md"));
        assert!(vault.links_into_protected("meta"));
        assert!(!vault.links_into_protected("other/deep/n.md"));
        assert!(!vault.links_into_protected("other"));
        vault.create_note("other/deep/n.md", b"x", false).unwrap();
    }

    #[test]
    fn a_chain_of_forty_links_resolves_and_forty_one_is_refused() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as link_dir;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_dir as link_dir;

        let (vdir, vault) = temp_vault();
        let root = vdir.path();
        std::fs::create_dir(root.join("real")).unwrap();
        link_dir("real", root.join("l40")).unwrap();
        for n in (1..40).rev() {
            link_dir(format!("l{}", n + 1), root.join(format!("l{n}"))).unwrap();
        }
        assert!(!vault.links_into_protected("l1/a.md"), "40 links resolve");
        link_dir("l1", root.join("l0")).unwrap();
        assert!(
            vault.links_into_protected("l0/a.md"),
            "41 links are refused"
        );
    }

    #[test]
    fn short_name_shapes_need_a_base_and_digits() {
        assert!(!Vault::names_protected_dir("GIT~"));
        assert!(!Vault::names_protected_dir("~1"));
        assert!(!Vault::names_protected_dir("GIT~x"));
        assert_eq!(Vault::names_protected_dir("GIT~1"), cfg!(windows));
    }

    #[test]
    fn remove_empty_dir_removes_an_empty_one_and_spares_protected_and_root() {
        let (vdir, vault) = temp_vault();
        std::fs::create_dir(vdir.path().join("empty")).unwrap();
        std::fs::create_dir(vdir.path().join(".git")).unwrap();
        assert!(vault.remove_empty_dir("empty"));
        assert!(!vdir.path().join("empty").exists());
        assert!(!vault.remove_empty_dir(".git"));
        assert!(vdir.path().join(".git").exists());
        assert!(!vault.remove_empty_dir(""));
    }

    #[test]
    fn reading_a_missing_note_or_a_directory_is_not_found() {
        let (vdir, vault) = temp_vault();
        std::fs::create_dir(vdir.path().join("d.md")).unwrap();
        assert_eq!(vault.read_note("nope.md").unwrap_err().code, Code::NotFound);
        assert_eq!(vault.read_note("d.md").unwrap_err().code, Code::NotFound);
        assert_eq!(vault.read_note("d.md/").unwrap_err().code, Code::NotFound);
    }

    #[test]
    fn a_ledger_lock_that_cannot_be_created_is_an_io_error_not_a_conflict() {
        let (vdir, vault) = temp_vault();
        // No `.analysant/` directory: creating the lock file fails for a reason other than "exists".
        assert_eq!(vault.ledger_lock().err().unwrap().code, Code::Io);
        std::fs::create_dir(vdir.path().join(".analysant")).unwrap();
        let held = vault.ledger_lock().unwrap();
        assert_eq!(vault.ledger_lock().err().unwrap().code, Code::Conflict);
        drop(held);
    }

    #[cfg(windows)]
    #[test]
    fn a_note_that_cannot_be_opened_is_an_io_error_not_not_found() {
        use std::os::windows::fs::OpenOptionsExt;
        let (vdir, vault) = temp_vault();
        std::fs::write(vdir.path().join("a.md"), b"x").unwrap();
        // Another process holds the file with no sharing allowed: the read fails, and the note exists.
        let _held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(vdir.path().join("a.md"))
            .unwrap();
        assert_eq!(vault.read_note("a.md").unwrap_err().code, Code::Io);
    }
}
