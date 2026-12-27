// SPDX-License-Identifier: MIT
//! Content-write tools: create_notes, append_notes, edit_sections, replace_text,
//! edit_properties.
//!
//! create/append are partial-success (independent items). edit_sections,
//! replace_text and edit_properties are all-or-nothing: the whole batch is
//! validated, then applied through the transaction engine
//! ([ADR-0011](../../../docs/adr/0011-error-envelope-and-structured-output.md)).

use std::collections::BTreeMap;

use editant::section::Scope;
use editant::{Code, Document, Op, frontmatter, patch};
use rmcp::handler::server::wrapper::{Json, Parameters};
use rmcp::schemars::JsonSchema;
use rmcp::{ErrorData, tool, tool_router};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::EditantServer;
use crate::envelope::{ApiError, MAX_WRITE_BYTES, batch_limit, write_size_error};
use crate::events::EventOp;
use crate::tools_read::ScopeArg;
use crate::vault_path::VaultPath;

/// Distinguish an omitted `value` (remove) from an explicit `null` (set null).
fn deserialize_some<'de, D>(d: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(d).map(Some)
}

fn body_has_frontmatter(content: &str) -> bool {
    let normalized = editant::text::normalize_newlines(content);
    Document::parse(&normalized).frontmatter.is_some()
}

// --- create_notes -----------------------------------------------------------

/// Request for `create_notes`: the notes to create.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateNotesRequest {
    /// The notes to create, each independent of the others.
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub notes: Vec<NoteInput>,
    /// When true, an existing note at a path is overwritten; when false, it is refused.
    #[serde(default)]
    pub overwrite: bool,
}

/// One note to create.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct NoteInput {
    /// Path segments root to leaf, the last ending in `.md`:
    /// `["dir", "note.md"]`. Missing directories are created. A segment may not
    /// contain `/` (SEGMENT): a title like `I/O` needs `I∕O` (U+2215) or `IO`.
    pub path: VaultPath,
    /// The note body (no leading `---` frontmatter block — pass frontmatter
    /// separately). Required unless `base` is given.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Frontmatter properties for the new note, as a JSON object; excluded when `base` is given.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frontmatter: Option<Value>,
    /// Copy this existing note verbatim (frontmatter and body). Excludes
    /// `content` and `frontmatter`.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<VaultPath>,
}

/// Response of `create_notes`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateNotesResponse {
    /// One result per requested note, in request order.
    pub created: Vec<CreateResult>,
    /// Present while git sync is failing: local commits are not on the remote
    /// (ADR-0019). Inspect and recover via sync_vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

/// Outcome of creating one note.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct CreateResult {
    /// The path of the note.
    pub path: VaultPath,
    /// Whether the note was created.
    pub created: bool,
    /// Why the note was not created; absent on success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

// --- append_notes -----------------------------------------------------------

/// Request for `append_notes`: the appends to perform.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct AppendNotesRequest {
    /// The appends to perform, each independent of the others.
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub appends: Vec<AppendInput>,
}

/// One append to a note.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct AppendInput {
    /// The path of the note to append to.
    pub path: VaultPath,
    /// Raw text added to the end of the note; no separator is inserted.
    pub content: String,
    /// When true, an absent note is created; when false, an absent note is an error.
    #[serde(default)]
    pub create_if_missing: bool,
}

/// Response of `append_notes`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AppendNotesResponse {
    /// One result per requested append, in request order.
    pub appended: Vec<AppendResult>,
    /// Present while git sync is failing (ADR-0019); see sync_vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

/// Outcome of appending to one note.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AppendResult {
    /// The path of the note.
    pub path: VaultPath,
    /// Whether the content was appended.
    pub appended: bool,
    /// Why the append failed; absent on success.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

// --- edit_sections ----------------------------------------------------------

/// The operation an `edit_sections` item performs on a section.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
#[schemars(crate = "rmcp::schemars")]
pub enum OperationArg {
    /// Replace the targeted span with `content`.
    Replace,
    /// Append `content` to the end of the targeted span.
    Append,
    /// Delete the targeted span.
    Delete,
    /// Insert `content` as a sibling block before the section.
    InsertBefore,
    /// Insert `content` as a sibling block after the section.
    InsertAfter,
    /// Rename the section's heading to `new_heading`.
    Rename,
    /// Move the section to `destination`.
    Move,
}

/// Request for `edit_sections`: the section edits to apply as one batch.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct EditSectionsRequest {
    /// The edits to apply; all are applied, or none are.
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub edits: Vec<EditItem>,
}

/// One section edit.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct EditItem {
    /// The path of the note to edit.
    pub path: VaultPath,
    /// Heading texts from the outermost heading down to the target section.
    pub heading_path: Vec<String>,
    /// Which of several identically named headings to target, counting from 1.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<usize>,
    /// What to do to the section.
    pub operation: OperationArg,
    /// Whether the edit covers the section's lead body only (`body`) or the lead body and its subsections (`section`).
    #[serde(default)]
    pub scope: ScopeArg,
    /// The text used by `replace`, `append`, `insert_before` and `insert_after`.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// The new heading text for `rename`.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_heading: Option<String>,
    /// Destination for the `move` operation.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<DestinationArg>,
    /// The content hash of the target as returned by `read_sections`; the edit is rejected if it no longer matches.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_hash: Option<String>,
}

/// Where a moved section is placed relative to the destination section.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema, Serialize)]
#[serde(rename_all = "lowercase")]
#[schemars(crate = "rmcp::schemars")]
pub enum PositionArg {
    /// Place the section before the destination section.
    Before,
    /// Place the section after the destination section.
    After,
}

/// The section a `move` places the moved section next to.
#[derive(Debug, Clone, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct DestinationArg {
    /// Heading texts from the outermost heading down to the destination section.
    pub heading_path: Vec<String>,
    /// Which of several identically named headings to use, counting from 1.
    #[serde(default)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<usize>,
    /// Whether the moved section goes before or after the destination section.
    pub position: PositionArg,
}

/// Response of `edit_sections`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct EditSectionsResponse {
    /// Whether every edit was applied; false means nothing was written.
    pub ok: bool,
    /// One entry per applied edit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied: Vec<AppliedEdit>,
    /// The errors that rejected the batch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ApiError>,
    /// Present while git sync is failing (ADR-0019); see sync_vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

// --- preview_sections / apply_sections (ADR-0031) ---------------------------------------------------

/// Request for `preview_sections`: section edits to one note, previewed without writing.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PreviewSectionsRequest {
    /// Section edits for ONE note (every item must name the same `path`).
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub edits: Vec<EditItem>,
}

/// Response of `preview_sections`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PreviewSectionsResponse {
    /// Whether the edits can be applied.
    pub ok: bool,
    /// What would change: the removed (`-`) and added (`+`) lines between the unchanged head and tail of the note.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diff: Option<String>,
    /// Pass this and the same `edits` to `apply_sections`. It binds the note's current bytes, the edit and the
    /// exact result, so `apply_sections` writes what was previewed or refuses with STALE.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// In an AnalysAnt project (a `.analysant/` directory exists): how many ledger lines the edit adds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ledger_lines_added: Option<usize>,
    /// The errors that prevent the edits from applying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ApiError>,
}

/// Request for `apply_sections`: the previewed edits and their token.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ApplySectionsRequest {
    /// The same edits that were previewed.
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub edits: Vec<EditItem>,
    /// The `token` from `preview_sections`.
    pub token: String,
}

/// Response of `apply_sections`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ApplySectionsResponse {
    /// Whether the edits were applied.
    pub ok: bool,
    /// The errors that prevented the edits from applying.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ApiError>,
    /// Present while git sync is failing (ADR-0019); see sync_vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

/// The one note a preview/apply request addresses, and its core edits.
fn single_note_edits(edits: &[EditItem]) -> Result<(VaultPath, Vec<editant::Edit>), Vec<ApiError>> {
    let Some(first) = edits.first() else {
        return Err(vec![ApiError {
            code: "MISSING_CONTENT".into(),
            message: "at least one edit is required".into(),
            index: None,
        }]);
    };
    let path = first.path.nfc();
    let mut core = Vec::with_capacity(edits.len());
    let mut errors = Vec::new();
    for (i, e) in edits.iter().enumerate() {
        if e.path.nfc() != path {
            errors.push(ApiError {
                code: "CONFLICT".into(),
                message: "preview_sections/apply_sections take edits for one note; use edit_sections for several".into(),
                index: Some(i),
            });
            continue;
        }
        match to_core_edit(e) {
            Ok(ce) => core.push(ce),
            Err(mut err) => {
                err.index = Some(i);
                errors.push(err);
            }
        }
    }
    if errors.is_empty() {
        Ok((path, core))
    } else {
        Err(errors)
    }
}

/// One applied section edit.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AppliedEdit {
    /// Index of the edit in the request.
    pub index: usize,
    /// The path of the edited note.
    pub path: VaultPath,
    /// The section's heading path after the edit; present for `rename` and `move`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_heading_path: Option<Vec<String>>,
    /// The content hash of the edited section after the edit, when it can be resolved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_hash: Option<String>,
}

fn to_core_edit(item: &EditItem) -> Result<editant::Edit, ApiError> {
    let operation = match item.operation {
        OperationArg::Replace => editant::Operation::Replace,
        OperationArg::Append => editant::Operation::Append,
        OperationArg::Delete => editant::Operation::Delete,
        OperationArg::InsertBefore => editant::Operation::InsertBefore,
        OperationArg::InsertAfter => editant::Operation::InsertAfter,
        OperationArg::Rename => editant::Operation::Rename,
        OperationArg::Move => editant::Operation::Move,
    };
    let destination = item.destination.as_ref().map(|d| editant::Destination {
        heading_path: d.heading_path.clone(),
        occurrence: d.occurrence,
        position: match d.position {
            PositionArg::Before => editant::Position::Before,
            PositionArg::After => editant::Position::After,
        },
    });
    Ok(editant::Edit {
        heading_path: item.heading_path.clone(),
        occurrence: item.occurrence,
        operation: Some(operation),
        scope: item.scope.into(),
        content: item.content.clone(),
        new_heading: item.new_heading.clone(),
        destination,
        expected_hash: item.expected_hash.clone(),
    })
}

/// Post-edit content_hash and the resulting heading path (for rename/move),
/// best-effort. `occ` is the occurrence to resolve the post-edit path by.
fn edit_outcome(new_source: &str, item: &EditItem) -> (Option<Vec<String>>, Option<String>) {
    let doc = Document::parse(new_source);
    let (path, scope, new_path, occ) = match item.operation {
        OperationArg::Rename => {
            let mut p = item.heading_path.clone();
            if let (Some(last), Some(nh)) = (p.last_mut(), item.new_heading.as_ref()) {
                *last = nh.clone();
            }
            (p.clone(), Scope::Section, Some(p), item.occurrence)
        }
        OperationArg::Move => {
            // The moved section keeps its own heading text; it becomes a sibling
            // of the destination anchor (or a top-level section at the root).
            let (Some(dest), Some(leaf)) = (item.destination.as_ref(), item.heading_path.last())
            else {
                return (None, None);
            };
            let mut p = dest.heading_path.clone();
            if p.is_empty() {
                p.push(leaf.clone());
            } else {
                *p.last_mut().expect("non-empty") = leaf.clone();
            }
            (p.clone(), Scope::Section, Some(p), None)
        }
        OperationArg::Replace | OperationArg::Append | OperationArg::Delete => (
            item.heading_path.clone(),
            item.scope.into(),
            None,
            item.occurrence,
        ),
        _ => return (None, None),
    };
    let idx = if path.is_empty() {
        Some(None)
    } else {
        doc.resolve_heading(&path, occ).ok().map(Some)
    };
    (
        new_path,
        idx.map(|i| doc.content_hash(new_source, i, scope)),
    )
}

// --- replace_text -----------------------------------------------------------

/// How many changed lines one item reports: enough to see where the edit
/// landed, never enough to re-send the note
/// ([ADR-0027](../../../docs/adr/0027-literal-text-replacement.md)).
const MAX_HITS: usize = 5;
/// Byte budget for one reported line, cut on a char boundary and marked.
const MAX_HIT_BYTES: usize = 160;

/// Request for `replace_text`: the literal substitutions to apply as one batch.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReplaceTextRequest {
    /// The substitutions to apply; all are applied, or none are.
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub replaces: Vec<ReplaceItem>,
    /// Report what would change without writing anything.
    #[serde(default)]
    pub dry_run: bool,
}

/// One literal text substitution in one note.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReplaceItem {
    /// The path of the note to change.
    pub path: VaultPath,
    /// The text to find, matched literally (byte-for-byte), never as a pattern.
    pub find: String,
    /// What each match becomes; empty deletes the match.
    pub replace: String,
    /// Restrict the search to one section; empty searches the whole note body.
    #[serde(default)]
    pub heading_path: Vec<String>,
    /// Which of several identically named headings to restrict the search to, counting from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub occurrence: Option<usize>,
    /// Whether the search covers the section's lead body only (`body`) or the lead body and its subsections (`section`).
    #[serde(default)]
    pub scope: ScopeArg,
    /// Replace every match instead of requiring exactly one.
    #[serde(default)]
    pub replace_all: bool,
    /// Assert the number of matches; the batch is rejected unless it holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_count: Option<usize>,
    /// The content hash of the restricted section as returned by `read_sections`; the item is rejected if it no longer matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_hash: Option<String>,
}

/// Response of `replace_text`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReplaceTextResponse {
    /// Whether every item was applied (or would be, for a dry run).
    pub ok: bool,
    /// One entry per item that applied.
    pub applied: Vec<AppliedReplace>,
    /// The errors that rejected the batch.
    pub errors: Vec<ApiError>,
    /// Echoes the request: `true` means nothing was written.
    pub dry_run: bool,
    /// Present while git sync is failing (ADR-0019); see sync_vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

/// One applied substitution.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct AppliedReplace {
    /// Index of the item in the request.
    pub index: usize,
    /// The path of the changed note.
    pub path: VaultPath,
    /// How many matches were replaced — may exceed the reported `hits`.
    pub replaced: usize,
    /// The first few changed lines, addressed in the resulting note.
    pub hits: Vec<ReplaceHit>,
}

/// One changed line reported for a substitution.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct ReplaceHit {
    /// 1-based line number in the note as it now reads.
    pub line: usize,
    /// That line after the replacement, truncated with `…` when long.
    pub text: String,
}

fn to_core_replacement(item: &ReplaceItem) -> editant::Replacement {
    editant::Replacement {
        heading_path: item.heading_path.clone(),
        occurrence: item.occurrence,
        scope: item.scope.into(),
        find: item.find.clone(),
        replace: item.replace.clone(),
        replace_all: item.replace_all,
        expected_count: item.expected_count,
        expected_hash: item.expected_hash.clone(),
    }
}

/// Bound one reported line to [`MAX_HIT_BYTES`], cutting on a char boundary.
fn truncate_hit(line: &str) -> String {
    if line.len() <= MAX_HIT_BYTES {
        return line.to_string();
    }
    let mut end = MAX_HIT_BYTES;
    while !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &line[..end])
}

// --- edit_properties --------------------------------------------------------

/// Request for `edit_properties`: the frontmatter changes to apply as one batch.
#[derive(Debug, Deserialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct EditPropertiesRequest {
    /// The property changes to apply; all are applied, or none are.
    #[schemars(length(max = 100))] // batch cap — keep in sync with MAX_BATCH
    pub edits: Vec<PropertyEdit>,
}

/// One frontmatter property change in one note.
#[derive(Debug, Deserialize, JsonSchema, Serialize)]
#[schemars(crate = "rmcp::schemars")]
pub struct PropertyEdit {
    /// The path of the note to change.
    pub path: VaultPath,
    /// The top-level frontmatter key to set or remove.
    pub key: String,
    /// Present (even `null`) sets the key; omitted removes it. Serialization
    /// mirrors that (`None` omitted), so a condensed commit-body call reads
    /// back faithfully.
    #[serde(
        default,
        deserialize_with = "deserialize_some",
        skip_serializing_if = "Option::is_none"
    )]
    pub value: Option<Value>,
}

/// Response of `edit_properties`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct EditPropertiesResponse {
    /// Whether every change was applied.
    pub ok: bool,
    /// One entry per applied change.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub applied: Vec<PropertyApplied>,
    /// The errors that rejected the batch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<ApiError>,
    /// Present while git sync is failing (ADR-0019); see sync_vault.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_warning: Option<String>,
}

/// One applied property change.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(crate = "rmcp::schemars")]
pub struct PropertyApplied {
    /// Index of the change in the request.
    pub index: usize,
    /// The path of the changed note.
    pub path: VaultPath,
    /// The key that was set or removed.
    pub key: String,
}

#[tool_router(router = write_router, vis = "pub(crate)")]
impl EditantServer {
    /// Create new notes (refusing to overwrite unless `overwrite` is set).
    #[tool(
        description = "Create one or more notes. content is the body only; pass frontmatter as a separate object (a leading --- block in content is rejected). Alternatively pass base — the path of an existing note to copy verbatim (frontmatter and body); base excludes content and frontmatter, so edit the copy afterwards with the other tools. Partial success: a failing note does not block the others. overwrite:false refuses an existing note.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    pub async fn create_notes(
        &self,
        Parameters(req): Parameters<CreateNotesRequest>,
    ) -> Result<Json<CreateNotesResponse>, ErrorData> {
        batch_limit(req.notes.len())?;
        let _guard = self.lock().write().await;
        let created: Vec<CreateResult> = req
            .notes
            .iter()
            .map(|note| {
                let rel = match note.path.rel() {
                    Ok(rel) => rel,
                    Err(e) => {
                        return CreateResult {
                            path: note.path.clone(),
                            created: false,
                            error: Some(ApiError::from_core(&e)),
                        };
                    }
                };
                let result = match (&note.base, &note.content) {
                    (Some(_), _) if note.content.is_some() || note.frontmatter.is_some() => {
                        Err(editant::Error::conflict(
                            "base copies a note verbatim; pass neither content nor frontmatter",
                        ))
                    }
                    (Some(base), _) => base
                        .rel()
                        .and_then(|base| self.vault().read_note(&base))
                        .and_then(|text| {
                            if text.len() > MAX_WRITE_BYTES {
                                return Err(write_size_error("note", text.len()));
                            }
                            self.vault().create_note(&rel, text.as_bytes(), req.overwrite)
                        }),
                    (None, None) => Err(editant::Error::new(
                        Code::MissingContent,
                        "content is required unless base is given",
                    )),
                    (None, Some(content)) if body_has_frontmatter(content) => {
                        Err(editant::Error::conflict(
                            "content must not start with a --- frontmatter block; pass frontmatter separately",
                        ))
                    }
                    (None, Some(content)) => {
                        let fm = note.frontmatter.clone().unwrap_or(Value::Null);
                        // The note keeps the ending and BOM of the content given; mixed endings are refused.
                        editant::text::refuse_mixed_endings(content)
                            .and_then(|()| {
                                frontmatter::with_frontmatter(
                                    &editant::text::normalize_newlines(content),
                                    &fm,
                                )
                            })
                            .map(|text| editant::text::restore_eol(content, text))
                            .and_then(|text| {
                            if text.len() > MAX_WRITE_BYTES {
                                return Err(write_size_error("note", text.len()));
                            }
                            self.vault().create_note(&rel, text.as_bytes(), req.overwrite)
                        })
                    }
                };
                match result {
                    Ok(()) => CreateResult { path: note.path.clone(), created: true, error: None },
                    Err(e) => CreateResult { path: note.path.clone(), created: false, error: Some(ApiError::from_core(&e)) },
                }
            })
            .collect();
        let ops: Vec<EventOp> = created
            .iter()
            .filter(|c| c.created)
            .filter_map(|c| c.path.rel().ok())
            .map(|path| EventOp::Create {
                path: self.stored_path(path),
            })
            .collect();
        for op in &ops {
            self.emit_event("create_notes", None, std::slice::from_ref(op));
        }
        self.auto_commit("create_notes", &ops, &req).await;
        Ok(Json(CreateNotesResponse {
            created,
            sync_warning: self.sync_warning(),
        }))
    }

    /// Append raw content to the end of notes (no separator inserted).
    #[tool(
        description = "Append raw content to the end of each note (no separator is inserted; include your own newline). Partial success. create_if_missing creates an absent note. For section-internal edits use edit_sections.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    pub async fn append_notes(
        &self,
        Parameters(req): Parameters<AppendNotesRequest>,
    ) -> Result<Json<AppendNotesResponse>, ErrorData> {
        batch_limit(req.appends.len())?;
        let _guard = self.lock().write().await;
        let mut appended = Vec::with_capacity(req.appends.len());
        let mut ops = Vec::new();
        for item in &req.appends {
            let result = self.append_one(item);
            if let (true, Ok(path)) = (result.appended, result.path.rel()) {
                let op = EventOp::Write {
                    path: self.stored_path(path),
                };
                self.emit_event("append_notes", None, std::slice::from_ref(&op));
                ops.push(op);
            }
            appended.push(result);
        }
        self.auto_commit("append_notes", &ops, &req).await;
        Ok(Json(AppendNotesResponse {
            appended,
            sync_warning: self.sync_warning(),
        }))
    }

    /// Edit note sections by heading path (all-or-nothing).
    #[tool(
        description = "Edit sections by heading_path: replace/append/delete (by scope body|section), insert_before/insert_after, rename (new_heading), move (to a destination section). append continues the section's text (after its last non-blank line, keeping the blank lines before the next heading); to append prose to the section itself use scope:\"body\" — with scope:\"section\" plain text joins the last subsection. replace keeps the blank lines the replaced span was framed by, so content need not carry the separator under the heading. insert_*/move place a sibling block, blank-line-separated on both sides. All-or-nothing: any rejected edit (unresolved/ambiguous heading, overlap, HASH_MISMATCH, HEADING_LEVEL) rejects the whole batch and nothing is written. Pass expected_hash from read_sections for optimistic concurrency.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    pub async fn edit_sections(
        &self,
        Parameters(req): Parameters<EditSectionsRequest>,
    ) -> Result<Json<EditSectionsResponse>, ErrorData> {
        batch_limit(req.edits.len())?;
        let _guard = self.lock().write().await;
        let mut r = self.run_edit_sections(&req.edits).await;
        r.sync_warning = self.sync_warning();
        Ok(Json(r))
    }

    /// Preview section edits and get a token that binds the preview to the apply.
    #[tool(
        description = "Preview section edits on ONE note without writing: returns the diff (removed and added lines) and a token. Edits are the same items as edit_sections, all for the same path. Then call apply_sections with the same edits and the token: it writes exactly the previewed result, or refuses with STALE if the note (or, in an AnalysAnt project, its ledger), the edit or the path changed since the preview. Nothing is written by this tool. In a vault with a `.analysant/` directory the preview also covers the ledger events the edit implies; if claims cannot be matched to the ledger without guessing (identical sentences added or removed) the preview is refused with AMBIGUOUS. Without a `.analysant/` directory no ledger is kept: edits carry no ledger, so claim ids are not tracked across edits (an edit never creates `.analysant/`).",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    pub async fn preview_sections(
        &self,
        Parameters(req): Parameters<PreviewSectionsRequest>,
    ) -> Result<Json<PreviewSectionsResponse>, ErrorData> {
        batch_limit(req.edits.len())?;
        let _guard = self.lock().read().await;
        let fail = |errors: Vec<ApiError>| PreviewSectionsResponse {
            ok: false,
            diff: None,
            token: None,
            ledger_lines_added: None,
            errors,
        };
        let (path, core_edits) = match single_note_edits(&req.edits) {
            Ok(v) => v,
            Err(errors) => return Ok(Json(fail(errors))),
        };
        let rel = match path.rel() {
            Ok(r) => r,
            Err(e) => return Ok(Json(fail(vec![ApiError::from_core(&e)]))),
        };
        Ok(Json(
            match self.vault().preview_sections(&rel, &core_edits) {
                Ok(p) if p.preview.replacement.len() > MAX_WRITE_BYTES => {
                    fail(vec![ApiError::from_core(&write_size_error(
                        "edited note",
                        p.preview.replacement.len(),
                    ))])
                }
                Ok(p) => PreviewSectionsResponse {
                    ok: true,
                    diff: Some(p.preview.diff),
                    token: Some(p.token),
                    ledger_lines_added: p.appended_ledger_events,
                    errors: vec![],
                },
                Err(editant::PreviewFailure::Edits(bes)) => fail(
                    bes.iter()
                        .map(|be| ApiError::at(be.index, &be.error))
                        .collect(),
                ),
                Err(editant::PreviewFailure::Other(e)) => fail(vec![ApiError::from_core(&e)]),
            },
        ))
    }

    /// Apply a previewed edit; refuses with STALE if anything changed since the preview.
    #[tool(
        description = "Apply the edits that preview_sections previewed, using its token. Writes exactly the previewed bytes (and, in an AnalysAnt project, the ledger update with them, as one transaction), or writes nothing and returns STALE with the reason: the note, the ledger, the edit or the path differs from the preview, or the token is not one this server issued for them. Never applies anything other than what was previewed; on STALE call preview_sections again.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    pub async fn apply_sections(
        &self,
        Parameters(req): Parameters<ApplySectionsRequest>,
    ) -> Result<Json<ApplySectionsResponse>, ErrorData> {
        batch_limit(req.edits.len())?;
        let _guard = self.lock().write().await;
        let fail = |errors: Vec<ApiError>| ApplySectionsResponse {
            ok: false,
            errors,
            sync_warning: None,
        };
        let (path, core_edits) = match single_note_edits(&req.edits) {
            Ok(v) => v,
            Err(errors) => return Ok(Json(fail(errors))),
        };
        let rel = match path.rel() {
            Ok(r) => r,
            Err(e) => return Ok(Json(fail(vec![ApiError::from_core(&e)]))),
        };
        match self.vault().apply_sections(&rel, &core_edits, &req.token) {
            Ok(receipt) => {
                let ops = EventOp::from_outcomes(&receipt.outcomes);
                self.emit_event("apply_sections", Some(&receipt.batch_id), &ops);
                self.auto_commit("apply_sections", &ops, &req.edits).await;
                Ok(Json(ApplySectionsResponse {
                    ok: true,
                    errors: vec![],
                    sync_warning: self.sync_warning(),
                }))
            }
            Err(e) => Ok(Json(fail(vec![ApiError::from_core(&e)]))),
        }
    }

    /// Replace literal text inside note bodies (all-or-nothing).
    #[tool(
        description = "Change literal text in place — the cheap path for typos, renamed terms, and corrected links: no reading the note first, no resending the surrounding text. One item = one (note, find) substitution inside the note body; frontmatter is never searched (use edit_properties). find is matched byte-for-byte — no regex, no case folding, and no CJK spacing/markup folding, so a search_notes hit for 전역지침 will not match the note's '전역 지침'. By default find must occur exactly once: 0 matches reject NOT_FOUND, 2+ reject AMBIGUOUS — narrow it with a longer find or a heading_path (+scope body|section, with optional expected_hash), or pass replace_all:true / expected_count:<n> to take every match. All-or-nothing: any rejected item (NOT_FOUND, AMBIGUOUS, COUNT_MISMATCH, HASH_MISMATCH, OVERLAP with another item) rejects the whole batch and nothing is written. Returns per item the replacement count plus the first few changed lines, numbered in the resulting note — never the note body. dry_run:true reports exactly that without writing. Structural change (adding, deleting, moving, renaming sections) belongs to edit_sections.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    pub async fn replace_text(
        &self,
        Parameters(req): Parameters<ReplaceTextRequest>,
    ) -> Result<Json<ReplaceTextResponse>, ErrorData> {
        batch_limit(req.replaces.len())?;
        let _guard = self.lock().write().await;
        let mut r = self.run_replace_text(&req.replaces, req.dry_run).await;
        r.sync_warning = self.sync_warning();
        Ok(Json(r))
    }

    /// Set or remove frontmatter properties (all-or-nothing).
    #[tool(
        description = "Set or remove top-level frontmatter properties. One item = one (note, key): value present (even null) sets it, value omitted removes it. All-or-nothing: removing an absent key or editing over broken YAML rejects the whole batch.",
        annotations(
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    pub async fn edit_properties(
        &self,
        Parameters(req): Parameters<EditPropertiesRequest>,
    ) -> Result<Json<EditPropertiesResponse>, ErrorData> {
        batch_limit(req.edits.len())?;
        let _guard = self.lock().write().await;
        let mut r = self.run_edit_properties(&req.edits).await;
        r.sync_warning = self.sync_warning();
        Ok(Json(r))
    }
}

impl EditantServer {
    fn append_one(&self, item: &AppendInput) -> AppendResult {
        let rel = match item.path.rel() {
            Ok(rel) => rel,
            Err(e) => {
                return AppendResult {
                    path: item.path.clone(),
                    appended: false,
                    error: Some(ApiError::from_core(&e)),
                };
            }
        };
        if let Err(e) = editant::Vault::validate_note_rel(&rel) {
            return AppendResult {
                path: item.path.clone(),
                appended: false,
                error: Some(ApiError::from_core(&e)),
            };
        }
        let base = match self.vault().read_note(&rel) {
            Ok(s) => s,
            Err(e) if e.code == Code::NotFound && item.create_if_missing => String::new(),
            Err(e) => {
                return AppendResult {
                    path: item.path.clone(),
                    appended: false,
                    error: Some(ApiError::from_core(&e)),
                };
            }
        };
        // Only the appended bytes are new: the note keeps its own CRLF/BOM, and the appended text takes the
        // note's ending (its own, if the note has no line break yet). Mixed endings are refused.
        for text in [&base, &item.content] {
            if let Err(e) = editant::text::refuse_mixed_endings(text) {
                return AppendResult {
                    path: item.path.clone(),
                    appended: false,
                    error: Some(ApiError::from_core(&e)),
                };
            }
        }
        let crlf = editant::text::uses_crlf(&base)
            .or_else(|| editant::text::uses_crlf(&item.content))
            .unwrap_or(false);
        let added = editant::text::normalize_newlines(&item.content)
            .replace('\n', if crlf { "\r\n" } else { "\n" });
        let combined = format!("{base}{added}");
        // Bound the resulting note, so repeated appends can't grow it unbounded.
        if combined.len() > MAX_WRITE_BYTES {
            return AppendResult {
                path: item.path.clone(),
                appended: false,
                error: Some(ApiError::from_core(&write_size_error(
                    "note",
                    combined.len(),
                ))),
            };
        }
        match self.vault().write_atomic(&rel, combined.as_bytes()) {
            Ok(()) => AppendResult {
                path: item.path.clone(),
                appended: true,
                error: None,
            },
            Err(e) => AppendResult {
                path: item.path.clone(),
                appended: false,
                error: Some(ApiError::from_core(&e)),
            },
        }
    }

    async fn run_edit_sections(&self, edits: &[EditItem]) -> EditSectionsResponse {
        // Group edits by path, keeping each edit's global index.
        let mut by_path: BTreeMap<VaultPath, Vec<(usize, &EditItem)>> = BTreeMap::new();
        for (i, e) in edits.iter().enumerate() {
            by_path.entry(e.path.nfc()).or_default().push((i, e));
        }

        let mut errors: Vec<ApiError> = Vec::new();
        let mut writes: Vec<Op> = Vec::new();
        let mut applied: Vec<AppliedEdit> = Vec::new();

        for (path, items) in &by_path {
            // Convert to core edits; collect conversion errors (e.g. move).
            let mut core_edits = Vec::new();
            let mut conv_ok = true;
            for (gi, item) in items {
                match to_core_edit(item) {
                    Ok(ce) => core_edits.push(ce),
                    Err(mut e) => {
                        e.index = Some(*gi);
                        errors.push(e);
                        conv_ok = false;
                    }
                }
            }
            if !conv_ok {
                continue;
            }

            let (rel, source) = match path.rel().and_then(|rel| {
                let source = self.vault().read_note(&rel)?;
                Ok((rel, source))
            }) {
                Ok(v) => v,
                Err(e) => {
                    errors.push(ApiError::at(items[0].0, &e));
                    continue;
                }
            };
            if let Err(e) = editant::text::refuse_mixed_endings(&source) {
                errors.push(ApiError::at(items[0].0, &e));
                continue;
            }
            match patch::patch_sections(&source, &core_edits)
                .map(|n| editant::text::restore_eol(&source, n))
            {
                Ok(new_source) if new_source.len() > MAX_WRITE_BYTES => {
                    // The edit would grow the note past the write limit; reject
                    // the whole batch (all-or-nothing) at the first item.
                    errors.push(ApiError::at(
                        items[0].0,
                        &write_size_error("edited note", new_source.len()),
                    ));
                }
                Ok(new_source) => {
                    for (li, (gi, item)) in items.iter().enumerate() {
                        let _ = li;
                        let (new_path, hash) = edit_outcome(&new_source, item);
                        applied.push(AppliedEdit {
                            index: *gi,
                            path: (*path).clone(),
                            new_heading_path: new_path,
                            content_hash: hash,
                        });
                    }
                    writes.push(Op::Write {
                        path: rel,
                        content: new_source.into_bytes(),
                    });
                }
                Err(batch_errors) => {
                    for be in batch_errors {
                        let gi = items[be.index].0;
                        errors.push(ApiError::at(gi, &be.error));
                    }
                }
            }
        }

        if !errors.is_empty() {
            errors.sort_by_key(|e| e.index);
            return EditSectionsResponse {
                ok: false,
                applied: vec![],
                errors,
                sync_warning: None,
            };
        }
        match self.vault().commit_batch(&writes) {
            Ok(receipt) => {
                let ops = EventOp::from_outcomes(&receipt.outcomes);
                self.emit_event("edit_sections", Some(&receipt.batch_id), &ops);
                self.auto_commit("edit_sections", &ops, &edits).await;
            }
            Err(e) => {
                return EditSectionsResponse {
                    ok: false,
                    applied: vec![],
                    errors: vec![ApiError::from_core(&e)],
                    sync_warning: None,
                };
            }
        }
        applied.sort_by_key(|a| a.index);
        EditSectionsResponse {
            ok: true,
            applied,
            errors: vec![],
            sync_warning: None,
        }
    }

    async fn run_replace_text(&self, items: &[ReplaceItem], dry_run: bool) -> ReplaceTextResponse {
        // Group by path, keeping each item's global index: one note is read,
        // rewritten, and written once however many items target it.
        let mut by_path: BTreeMap<VaultPath, Vec<(usize, &ReplaceItem)>> = BTreeMap::new();
        for (i, it) in items.iter().enumerate() {
            by_path.entry(it.path.nfc()).or_default().push((i, it));
        }

        let mut errors: Vec<ApiError> = Vec::new();
        let mut writes: Vec<Op> = Vec::new();
        let mut applied: Vec<AppliedReplace> = Vec::new();

        for (path, group) in &by_path {
            let (rel, source) = match path.rel().and_then(|rel| {
                let source = self.vault().read_note(&rel)?;
                Ok((rel, source))
            }) {
                Ok(v) => v,
                Err(e) => {
                    errors.push(ApiError::at(group[0].0, &e));
                    continue;
                }
            };
            let core: Vec<editant::Replacement> = group
                .iter()
                .map(|(_, it)| to_core_replacement(it))
                .collect();
            if let Err(e) = editant::text::refuse_mixed_endings(&source) {
                errors.push(ApiError::at(group[0].0, &e));
                continue;
            }
            match editant::replace_text(&source, &core)
                .map(|(n, h)| (editant::text::restore_eol(&source, n), h))
            {
                Ok((new_source, _)) if new_source.len() > MAX_WRITE_BYTES => {
                    // The replacement would grow the note past the write limit;
                    // reject the whole batch (all-or-nothing) at the first item.
                    errors.push(ApiError::at(
                        group[0].0,
                        &write_size_error("replaced note", new_source.len()),
                    ));
                }
                Ok((new_source, hits)) => {
                    for (li, (gi, _)) in group.iter().enumerate() {
                        applied.push(AppliedReplace {
                            index: *gi,
                            path: (*path).clone(),
                            replaced: hits[li].len(),
                            hits: hits[li]
                                .iter()
                                .take(MAX_HITS)
                                .map(|h| ReplaceHit {
                                    line: h.line,
                                    text: truncate_hit(&h.text),
                                })
                                .collect(),
                        });
                    }
                    writes.push(Op::Write {
                        path: rel,
                        content: new_source.into_bytes(),
                    });
                }
                Err(batch_errors) => {
                    for be in batch_errors {
                        errors.push(ApiError::at(group[be.index].0, &be.error));
                    }
                }
            }
        }

        if !errors.is_empty() {
            errors.sort_by_key(|e| e.index);
            return ReplaceTextResponse {
                ok: false,
                applied: vec![],
                errors,
                dry_run,
                sync_warning: None,
            };
        }
        applied.sort_by_key(|a| a.index);
        if dry_run {
            return ReplaceTextResponse {
                ok: true,
                applied,
                errors: vec![],
                dry_run: true,
                sync_warning: None,
            };
        }
        match self.vault().commit_batch(&writes) {
            Ok(receipt) => {
                let ops = EventOp::from_outcomes(&receipt.outcomes);
                self.emit_event("replace_text", Some(&receipt.batch_id), &ops);
                self.auto_commit("replace_text", &ops, &items).await;
            }
            Err(e) => {
                return ReplaceTextResponse {
                    ok: false,
                    applied: vec![],
                    errors: vec![ApiError::from_core(&e)],
                    dry_run: false,
                    sync_warning: None,
                };
            }
        }
        ReplaceTextResponse {
            ok: true,
            applied,
            errors: vec![],
            dry_run: false,
            sync_warning: None,
        }
    }

    async fn run_edit_properties(&self, edits: &[PropertyEdit]) -> EditPropertiesResponse {
        // Apply per path in order, accumulating into one new content per path.
        let mut by_path: BTreeMap<VaultPath, Vec<(usize, &PropertyEdit)>> = BTreeMap::new();
        for (i, e) in edits.iter().enumerate() {
            by_path.entry(e.path.nfc()).or_default().push((i, e));
        }

        let mut errors: Vec<ApiError> = Vec::new();
        let mut writes: Vec<Op> = Vec::new();
        let mut applied: Vec<PropertyApplied> = Vec::new();

        for (path, items) in &by_path {
            let (rel, mut source) = match path.rel().and_then(|rel| {
                let source = self.vault().read_note(&rel)?;
                Ok((rel, source))
            }) {
                Ok(v) => v,
                Err(e) => {
                    errors.push(ApiError::at(items[0].0, &e));
                    continue;
                }
            };
            if let Err(e) = editant::text::refuse_mixed_endings(&source) {
                errors.push(ApiError::at(items[0].0, &e));
                continue;
            }
            let original = source.clone();
            let mut path_ok = true;
            for (gi, edit) in items {
                let result = match &edit.value {
                    Some(v) => frontmatter::set_property(&source, &edit.key, v),
                    None => {
                        // Removing an absent key is a rejection (not a silent no-op).
                        match frontmatter::has_property(&source, &edit.key) {
                            Ok(true) => frontmatter::remove_property(&source, &edit.key),
                            Ok(false) => Err(editant::Error::not_found(format!(
                                "cannot remove absent key: {}",
                                edit.key
                            ))),
                            Err(e) => Err(e),
                        }
                    }
                };
                match result {
                    Ok(new_source) => {
                        source = new_source;
                        applied.push(PropertyApplied {
                            index: *gi,
                            path: (*path).clone(),
                            key: edit.key.clone(),
                        });
                    }
                    Err(e) => {
                        errors.push(ApiError::at(*gi, &e));
                        path_ok = false;
                        break;
                    }
                }
            }
            if path_ok {
                source = editant::text::restore_eol(&original, source);
            }
            if path_ok && source.len() > MAX_WRITE_BYTES {
                errors.push(ApiError::at(
                    items[0].0,
                    &write_size_error("note", source.len()),
                ));
                path_ok = false;
            }
            if path_ok {
                writes.push(Op::Write {
                    path: rel,
                    content: source.into_bytes(),
                });
            }
        }

        if !errors.is_empty() {
            errors.sort_by_key(|e| e.index);
            return EditPropertiesResponse {
                ok: false,
                applied: vec![],
                errors,
                sync_warning: None,
            };
        }
        match self.vault().commit_batch(&writes) {
            Ok(receipt) => {
                let ops = EventOp::from_outcomes(&receipt.outcomes);
                self.emit_event("edit_properties", Some(&receipt.batch_id), &ops);
                self.auto_commit("edit_properties", &ops, &edits).await;
            }
            Err(e) => {
                return EditPropertiesResponse {
                    ok: false,
                    applied: vec![],
                    errors: vec![ApiError::from_core(&e)],
                    sync_warning: None,
                };
            }
        }
        applied.sort_by_key(|a| a.index);
        EditPropertiesResponse {
            ok: true,
            applied,
            errors: vec![],
            sync_warning: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use editant::Vault;
    use rmcp::handler::server::wrapper::Parameters;
    use serde_json::json;

    fn server(notes: &[(&str, &str)]) -> (tempfile::TempDir, EditantServer) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap();
        for (p, b) in notes {
            vault.write_atomic(p, b.as_bytes()).unwrap();
        }
        (dir, EditantServer::new(vault))
    }

    #[tokio::test]
    async fn append_refuses_a_path_that_is_not_a_note() {
        let (dir, s) = server(&[]);
        let req = serde_json::from_value(json!({"appends": [
            {"path": ["run.sh"], "content": "echo\n", "create_if_missing": true}
        ]}))
        .unwrap();

        let r = s.append_notes(Parameters(req)).await.unwrap().0;

        assert_eq!(r.appended[0].error.as_ref().unwrap().code, "SUFFIX");
        assert!(!dir.path().join("run.sh").exists());
    }

    #[tokio::test]
    async fn two_spellings_of_one_note_in_a_batch_are_one_note() {
        let nfc = "\u{d55c}.md";
        let nfd = "\u{1112}\u{1161}\u{11ab}.md";
        let read = |dir: &tempfile::TempDir| std::fs::read_to_string(dir.path().join(nfc)).unwrap();

        let (dir, s) = server(&[(nfc, "# A\none\n\n# B\ntwo\n")]);
        let req = serde_json::from_value(json!({"edits": [
            {"path": [nfc], "heading_path": ["A"], "operation": "replace", "content": "new A\n"},
            {"path": [nfd], "heading_path": ["B"], "operation": "replace", "content": "new B\n"}
        ]}))
        .unwrap();
        assert!(s.edit_sections(Parameters(req)).await.unwrap().0.ok);
        assert_eq!(read(&dir), "# A\nnew A\n\n# B\nnew B\n");

        let (dir, s) = server(&[(nfc, "alpha beta\n")]);
        let req = serde_json::from_value(json!({"replaces": [
            {"path": [nfc], "find": "alpha", "replace": "ALPHA"},
            {"path": [nfd], "find": "beta", "replace": "BETA"}
        ]}))
        .unwrap();
        assert!(s.replace_text(Parameters(req)).await.unwrap().0.ok);
        assert_eq!(read(&dir), "ALPHA BETA\n");

        let (dir, s) = server(&[(nfc, "body\n")]);
        let req = serde_json::from_value(json!({"edits": [
            {"path": [nfc], "key": "a", "value": 1},
            {"path": [nfd], "key": "b", "value": 2}
        ]}))
        .unwrap();
        assert!(s.edit_properties(Parameters(req)).await.unwrap().0.ok);
        assert_eq!(read(&dir), "---\na: 1\nb: 2\n---\nbody\n");
    }

    #[test]
    fn condensed_write_responses_satisfy_their_schemas() {
        use crate::envelope::assert_condensed_satisfies_schema;
        use rmcp::schemars::schema_for;
        assert_condensed_satisfies_schema(
            schema_for!(EditSectionsResponse),
            EditSectionsResponse {
                ok: true,
                applied: vec![],
                errors: vec![],
                sync_warning: None,
            },
        );
        assert_condensed_satisfies_schema(
            schema_for!(EditPropertiesResponse),
            EditPropertiesResponse {
                ok: true,
                applied: vec![],
                errors: vec![],
                sync_warning: None,
            },
        );
        assert_condensed_satisfies_schema(
            schema_for!(ReplaceTextResponse),
            ReplaceTextResponse {
                ok: true,
                applied: vec![],
                errors: vec![],
                dry_run: false,
                sync_warning: None,
            },
        );
    }

    #[tokio::test]
    async fn batch_over_100_is_rejected() {
        let (_d, s) = server(&[]);
        let notes: Vec<NoteInput> = (0..101)
            .map(|i| NoteInput {
                path: format!("n{i}.md").into(),
                content: Some("x".into()),
                frontmatter: None,
                base: None,
            })
            .collect();
        let result = s
            .create_notes(Parameters(CreateNotesRequest {
                notes,
                overwrite: false,
            }))
            .await;
        let err = result.err().expect("over-limit batch must be rejected");
        assert!(format!("{err:?}").contains("exceeds"), "got: {err:?}");
    }

    #[tokio::test]
    async fn the_tool_surface_obeys_the_vault_own_path_rules() {
        use unicode_normalization::UnicodeNormalization;

        let (dir, s) = server(&[]);
        let decomposed: String = "노트.md".nfd().collect();
        assert_ne!(decomposed, "노트.md", "the fixture must actually differ");

        let result = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![
                    NoteInput {
                        path: "script.sh".into(),
                        content: Some("echo hi\n".to_string()),
                        frontmatter: None,
                        base: None,
                    },
                    NoteInput {
                        path: decomposed.into(),
                        content: Some("body\n".to_string()),
                        frontmatter: None,
                        base: None,
                    },
                ],
                overwrite: false,
            }))
            .await
            .unwrap();

        assert!(
            !result.0.created[0].created,
            "the rule that decides what a listing shows belongs to the vault, so \
             every way in obeys it — not only the transfer API"
        );
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(!names.iter().any(|n| n == "script.sh"), "got {names:?}");
        assert!(
            names.iter().any(|n| n == "노트.md"),
            "a decomposed name written through the tool surface is composed too: \
             got {names:?}"
        );
    }

    #[tokio::test]
    async fn oversized_writes_are_rejected_per_tool() {
        let (_d, s) = server(&[("seed.md", "# A\nbody\n")]);
        let big = "z".repeat(MAX_WRITE_BYTES + 1);

        // create: per-item TOO_LARGE, siblings unaffected (partial success).
        let r = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![
                    NoteInput {
                        path: "big.md".into(),
                        content: Some(big.clone()),
                        frontmatter: None,
                        base: None,
                    },
                    NoteInput {
                        path: "small.md".into(),
                        content: Some("ok\n".into()),
                        frontmatter: None,
                        base: None,
                    },
                ],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert!(!r.created[0].created);
        assert_eq!(r.created[0].error.as_ref().unwrap().code, "TOO_LARGE");
        assert!(r.created[1].created);
        assert!(!s.vault().exists("big.md").unwrap());

        // append: bounded by the resulting note size.
        let r = s
            .append_notes(Parameters(AppendNotesRequest {
                appends: vec![AppendInput {
                    path: "seed.md".into(),
                    content: big.clone(),
                    create_if_missing: false,
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(!r.appended[0].appended);
        assert_eq!(r.appended[0].error.as_ref().unwrap().code, "TOO_LARGE");
        assert_eq!(s.vault().read_note("seed.md").unwrap(), "# A\nbody\n");

        // edit_sections: all-or-nothing rejection.
        let r = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![EditItem {
                    path: "seed.md".into(),
                    heading_path: vec!["A".into()],
                    occurrence: None,
                    operation: OperationArg::Replace,
                    scope: ScopeArg::Body,
                    content: Some(big.clone()),
                    new_heading: None,
                    destination: None,
                    expected_hash: None,
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(!r.ok);
        assert_eq!(r.errors[0].code, "TOO_LARGE");
        assert_eq!(s.vault().read_note("seed.md").unwrap(), "# A\nbody\n");
    }

    #[tokio::test]
    async fn create_notes_writes_body_and_frontmatter() {
        let (_d, s) = server(&[]);
        let resp = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![NoteInput {
                    path: "n.md".into(),
                    content: Some("# Body\n".into()),
                    frontmatter: Some(json!({"status": "draft"})),
                    base: None,
                }],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert!(resp.created[0].created);
        assert_eq!(
            s.vault().read_note("n.md").unwrap(),
            "---\nstatus: draft\n---\n# Body\n"
        );
    }

    #[tokio::test]
    async fn create_notes_refuses_existing_and_double_frontmatter() {
        let (_d, s) = server(&[("exists.md", "old")]);
        let resp = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![
                    NoteInput {
                        path: "exists.md".into(),
                        content: Some("new".into()),
                        frontmatter: None,
                        base: None,
                    },
                    NoteInput {
                        path: "dbl.md".into(),
                        content: Some("---\nx: 1\n---\nbody\n".into()),
                        frontmatter: None,
                        base: None,
                    },
                ],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert_eq!(resp.created[0].error.as_ref().unwrap().code, "CONFLICT");
        assert_eq!(resp.created[1].error.as_ref().unwrap().code, "CONFLICT");
        assert_eq!(s.vault().read_note("exists.md").unwrap(), "old");
    }

    #[tokio::test]
    async fn create_notes_base_copies_a_note_verbatim() {
        let tpl = "---\nstatus: draft\n---\n# Tpl\nbody\n";
        let (_d, s) = server(&[("tpl.md", tpl)]);
        let resp = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![NoteInput {
                    path: "new.md".into(),
                    content: None,
                    frontmatter: None,
                    base: Some("tpl.md".into()),
                }],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert!(resp.created[0].created, "{:?}", resp.created[0].error);
        assert_eq!(s.vault().read_note("new.md").unwrap(), tpl);
        assert_eq!(s.vault().read_note("tpl.md").unwrap(), tpl);
    }

    #[tokio::test]
    async fn create_notes_base_excludes_content_and_frontmatter() {
        let (_d, s) = server(&[("tpl.md", "body\n")]);
        let resp = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![
                    NoteInput {
                        path: "a.md".into(),
                        content: Some("x\n".into()),
                        frontmatter: None,
                        base: Some("tpl.md".into()),
                    },
                    NoteInput {
                        path: "b.md".into(),
                        content: None,
                        frontmatter: Some(json!({"k": 1})),
                        base: Some("tpl.md".into()),
                    },
                ],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert_eq!(resp.created[0].error.as_ref().unwrap().code, "CONFLICT");
        assert_eq!(resp.created[1].error.as_ref().unwrap().code, "CONFLICT");
        assert!(!s.vault().exists("a.md").unwrap());
        assert!(!s.vault().exists("b.md").unwrap());
    }

    #[tokio::test]
    async fn create_notes_base_missing_is_not_found() {
        let (_d, s) = server(&[]);
        let resp = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![NoteInput {
                    path: "new.md".into(),
                    content: None,
                    frontmatter: None,
                    base: Some("absent.md".into()),
                }],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert_eq!(resp.created[0].error.as_ref().unwrap().code, "NOT_FOUND");
        assert!(!s.vault().exists("new.md").unwrap());
    }

    #[tokio::test]
    async fn create_notes_without_content_or_base_is_rejected() {
        let (_d, s) = server(&[]);
        let resp = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![NoteInput {
                    path: "new.md".into(),
                    content: None,
                    frontmatter: None,
                    base: None,
                }],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert_eq!(
            resp.created[0].error.as_ref().unwrap().code,
            "MISSING_CONTENT"
        );
        assert!(!s.vault().exists("new.md").unwrap());
    }

    #[tokio::test]
    async fn append_notes_appends_and_creates() {
        let (_d, s) = server(&[("log.md", "line1\n")]);
        let resp = s
            .append_notes(Parameters(AppendNotesRequest {
                appends: vec![
                    AppendInput {
                        path: "log.md".into(),
                        content: "line2\n".into(),
                        create_if_missing: false,
                    },
                    AppendInput {
                        path: "new.md".into(),
                        content: "fresh\n".into(),
                        create_if_missing: true,
                    },
                    AppendInput {
                        path: "absent.md".into(),
                        content: "x".into(),
                        create_if_missing: false,
                    },
                ],
            }))
            .await
            .unwrap()
            .0;
        assert!(resp.appended[0].appended && resp.appended[1].appended);
        assert!(!resp.appended[2].appended);
        assert_eq!(s.vault().read_note("log.md").unwrap(), "line1\nline2\n");
        assert_eq!(s.vault().read_note("new.md").unwrap(), "fresh\n");
    }

    #[tokio::test]
    async fn edit_sections_applies_or_rejects_whole_batch() {
        let (_d, s) = server(&[("a.md", "# A\nold\n")]);
        // Good edit succeeds.
        let ok = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![EditItem {
                    path: "a.md".into(),
                    heading_path: vec!["A".into()],
                    occurrence: None,
                    operation: OperationArg::Replace,
                    scope: ScopeArg::Body,
                    content: Some("new".into()),
                    new_heading: None,
                    destination: None,
                    expected_hash: None,
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(ok.ok);
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nnew\n");

        // A batch with an unresolved heading rejects entirely; the note is untouched.
        let bad = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![
                    EditItem {
                        path: "a.md".into(),
                        heading_path: vec!["A".into()],
                        occurrence: None,
                        operation: OperationArg::Replace,
                        scope: ScopeArg::Body,
                        content: Some("zzz".into()),
                        new_heading: None,
                        destination: None,
                        expected_hash: None,
                    },
                    EditItem {
                        path: "a.md".into(),
                        heading_path: vec!["Nope".into()],
                        occurrence: None,
                        operation: OperationArg::Replace,
                        scope: ScopeArg::Body,
                        content: Some("x".into()),
                        new_heading: None,
                        destination: None,
                        expected_hash: None,
                    },
                ],
            }))
            .await
            .unwrap()
            .0;
        assert!(!bad.ok);
        assert!(!bad.errors.is_empty());
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nnew\n");
    }

    #[tokio::test]
    async fn expected_hash_refuses_a_changed_section_and_accepts_the_one_that_was_read() {
        let text = "# A\nold\n";
        let (_d, s) = server(&[("a.md", text)]);
        let item = |hash: String| EditItem {
            path: "a.md".into(),
            heading_path: vec!["A".into()],
            occurrence: None,
            operation: OperationArg::Replace,
            scope: ScopeArg::Body,
            content: Some("new".into()),
            new_heading: None,
            destination: None,
            expected_hash: Some(hash),
        };
        let stale = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![item("00000000".into())],
            }))
            .await
            .unwrap()
            .0;
        assert!(!stale.ok);
        assert_eq!(stale.errors[0].code, "HASH_MISMATCH");
        assert_eq!(s.vault().read_note("a.md").unwrap(), text);

        let doc = editant::Document::parse(text);
        let idx = doc.resolve_heading(&["A".to_string()], None).unwrap();
        let hash = doc.content_hash(text, Some(idx), editant::section::Scope::Body);
        let fresh = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![item(hash)],
            }))
            .await
            .unwrap()
            .0;
        assert!(ok_or_dump(&fresh));
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nnew\n");
    }

    #[tokio::test]
    async fn edit_sections_move_relocates_a_section() {
        let (_d, s) = server(&[("a.md", "# A\nax\n# B\nbx\n")]);
        let resp = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![EditItem {
                    path: "a.md".into(),
                    heading_path: vec!["A".into()],
                    occurrence: None,
                    operation: OperationArg::Move,
                    scope: ScopeArg::Section,
                    content: None,
                    new_heading: None,
                    destination: Some(DestinationArg {
                        heading_path: vec!["B".into()],
                        occurrence: None,
                        position: PositionArg::After,
                    }),
                    expected_hash: None,
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(ok_or_dump(&resp));
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# B\nbx\n\n# A\nax\n");
        // The move echoes the section's new heading path and content_hash.
        assert_eq!(
            resp.applied[0].new_heading_path,
            Some(vec!["A".to_string()])
        );
        assert!(resp.applied[0].content_hash.is_some());
    }

    fn ok_or_dump(r: &EditSectionsResponse) -> bool {
        assert!(r.ok, "edit failed: {:?}", r.errors);
        r.ok
    }

    #[tokio::test]
    async fn edit_properties_set_remove_and_reject_absent() {
        let (_d, s) = server(&[("p.md", "---\na: 1\n---\nbody\n")]);
        // Set b, remove a.
        let ok = s
            .edit_properties(Parameters(EditPropertiesRequest {
                edits: vec![
                    PropertyEdit {
                        path: "p.md".into(),
                        key: "b".into(),
                        value: Some(json!("two")),
                    },
                    PropertyEdit {
                        path: "p.md".into(),
                        key: "a".into(),
                        value: None,
                    },
                ],
            }))
            .await
            .unwrap()
            .0;
        assert!(ok.ok);
        let fm = frontmatter::parse(&s.vault().read_note("p.md").unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(fm["b"], json!("two"));
        assert!(fm.as_object().unwrap().get("a").is_none());

        // Removing an absent key rejects the whole batch.
        let bad = s
            .edit_properties(Parameters(EditPropertiesRequest {
                edits: vec![PropertyEdit {
                    path: "p.md".into(),
                    key: "ghost".into(),
                    value: None,
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(!bad.ok);
        assert_eq!(bad.errors[0].code, "NOT_FOUND");
    }

    #[tokio::test]
    async fn every_write_takes_a_note_at_the_size_limit_and_refuses_one_byte_more() {
        // `head`, then filler and a newline: `n` bytes in all.
        fn note_of(head: &str, n: usize) -> String {
            format!("{head}{}\n", "z".repeat(n - head.len() - 1))
        }
        fn req<T: serde::de::DeserializeOwned>(v: serde_json::Value) -> Parameters<T> {
            Parameters(serde_json::from_value(v).unwrap())
        }
        let code = |e: Option<&ApiError>| e.map(|e| e.code.to_string());

        for (n, want) in [
            (MAX_WRITE_BYTES, None),
            (MAX_WRITE_BYTES + 1, Some("TOO_LARGE".to_string())),
        ] {
            // create_notes, from content and from a note to copy.
            let (_d, s) = server(&[("base.md", &note_of("", n))]);
            let notes = json!({"notes": [
                {"path": ["new.md"], "content": note_of("", n)},
                {"path": ["copy.md"], "base": ["base.md"]}
            ]});
            let r = s.create_notes(req(notes)).await.unwrap().0;
            assert_eq!(code(r.created[0].error.as_ref()), want, "create {n}");
            assert_eq!(code(r.created[1].error.as_ref()), want, "copy {n}");

            // append_notes, bounded by the resulting note.
            let (_d, s) = server(&[("n.md", &note_of("", n - 2))]);
            let appends = json!({"appends": [{"path": ["n.md"], "content": "a\n"}]});
            let r = s.append_notes(req(appends)).await.unwrap().0;
            assert_eq!(code(r.appended[0].error.as_ref()), want, "append {n}");

            // preview_sections and edit_sections.
            let (_d, s) = server(&[("n.md", "# A\nx\n")]);
            let edits = json!({"edits": [{"path": ["n.md"], "heading_path": ["A"],
                "operation": "replace", "content": note_of("", n - 4)}]});
            let r = s.preview_sections(req(edits.clone())).await.unwrap().0;
            assert_eq!(code(r.errors.first()), want, "preview {n}");
            let r = s.edit_sections(req(edits)).await.unwrap().0;
            assert_eq!(code(r.errors.first()), want, "edit {n}");

            // replace_text.
            let (_d, s) = server(&[("n.md", &note_of("# A\nq", n - 1))]);
            let replaces = json!({"replaces": [{"path": ["n.md"], "find": "q", "replace": "qq"}]});
            let r = s.replace_text(req(replaces)).await.unwrap().0;
            assert_eq!(code(r.errors.first()), want, "replace {n}");

            // edit_properties, with a change that keeps the length.
            let (_d, s) = server(&[("n.md", &note_of("---\na: 1\n---\n", n))]);
            let edits = json!({"edits": [{"path": ["n.md"], "key": "a", "value": 2}]});
            let r = s.edit_properties(req(edits)).await.unwrap().0;
            assert_eq!(code(r.errors.first()), want, "properties {n}");
        }
    }

    #[tokio::test]
    async fn the_hash_an_edit_returns_is_accepted_by_the_next_edit_of_that_section() {
        async fn edit(s: &EditantServer, item: serde_json::Value) -> EditSectionsResponse {
            let req = serde_json::from_value(json!({"edits": [item]})).unwrap();
            s.edit_sections(Parameters(req)).await.unwrap().0
        }
        for (operation, scope) in [
            ("replace", "body"),
            ("append", "body"),
            ("delete", "body"),
            ("rename", "section"),
        ] {
            let (_d, s) = server(&[("n.md", "# A\nold\n\n# Z\nkeep\n")]);
            let mut item = json!({"path": ["n.md"], "heading_path": ["A"],
                "operation": operation, "scope": scope});
            match operation {
                "rename" => item["new_heading"] = json!("B"),
                "delete" => {}
                _ => item["content"] = json!("new\n"),
            }
            let first = edit(&s, item).await;
            assert!(first.ok, "{operation}: {:?}", first.errors);

            let heading = if operation == "rename" { "B" } else { "A" };
            let renamed = (operation == "rename").then(|| vec!["B".to_string()]);
            assert_eq!(first.applied[0].new_heading_path, renamed, "{operation}");
            let hash = first.applied[0].content_hash.clone();
            assert!(hash.is_some(), "{operation} returns a hash");

            let next = json!({"path": ["n.md"], "heading_path": [heading],
                "operation": "replace", "scope": scope, "content": "again\n",
                "expected_hash": hash});
            let second = edit(&s, next).await;
            assert!(second.ok, "{operation}: {:?}", second.errors);
        }
    }

    #[test]
    fn a_long_hit_line_is_cut_on_a_char_boundary_and_marked() {
        // Two-byte characters, so the byte at MAX_HIT_BYTES is inside a character for an odd shift.
        for lead in ["", "a"] {
            let line = format!("{lead}{}", "é".repeat(MAX_HIT_BYTES));
            let mut cut = MAX_HIT_BYTES;
            while !line.is_char_boundary(cut) {
                cut -= 1;
            }
            assert_eq!(
                truncate_hit(&line),
                format!("{}…", &line[..cut]),
                "lead {lead:?}"
            );
        }
        let short = "é".repeat(MAX_HIT_BYTES / 2);
        assert_eq!(
            truncate_hit(&short),
            short,
            "a line within the bound is returned whole"
        );
    }

    #[tokio::test]
    async fn edit_sections_with_one_bad_item_changes_no_note() {
        let (_d, s) = server(&[("p.md", "# A\nold\n"), ("q.md", "# B\nold\n")]);
        let before_p = s.vault().read_note("p.md").unwrap();
        let before_q = s.vault().read_note("q.md").unwrap();
        let item = |path: &str, heading: &str| EditItem {
            path: path.into(),
            heading_path: vec![heading.into()],
            occurrence: None,
            operation: OperationArg::Replace,
            scope: ScopeArg::Body,
            content: Some("new".into()),
            new_heading: None,
            destination: None,
            expected_hash: None,
        };
        // The first note's edit is good, the second note's heading does not exist.
        let bad = s
            .edit_sections(Parameters(EditSectionsRequest {
                edits: vec![item("p.md", "A"), item("q.md", "Nope")],
            }))
            .await
            .unwrap()
            .0;
        assert!(!bad.ok);
        assert_eq!(s.vault().read_note("p.md").unwrap(), before_p);
        assert_eq!(s.vault().read_note("q.md").unwrap(), before_q);
    }

    #[tokio::test]
    async fn edit_properties_with_one_bad_item_changes_no_note() {
        let (_d, s) = server(&[
            ("p.md", "---\na: 1\n---\nbody\n"),
            ("q.md", "---\nc: 2\n---\nbody\n"),
        ]);
        let before_p = s.vault().read_note("p.md").unwrap();
        let before_q = s.vault().read_note("q.md").unwrap();
        let bad = s
            .edit_properties(Parameters(EditPropertiesRequest {
                edits: vec![
                    PropertyEdit {
                        path: "p.md".into(),
                        key: "b".into(),
                        value: Some(json!("two")),
                    },
                    PropertyEdit {
                        path: "q.md".into(),
                        key: "ghost".into(),
                        value: None,
                    },
                ],
            }))
            .await
            .unwrap()
            .0;
        assert!(!bad.ok);
        assert_eq!(s.vault().read_note("p.md").unwrap(), before_p);
        assert_eq!(s.vault().read_note("q.md").unwrap(), before_q);
    }

    fn replace_item(path: &str, find: &str, replace: &str) -> ReplaceItem {
        ReplaceItem {
            path: path.into(),
            find: find.into(),
            replace: replace.into(),
            heading_path: vec![],
            occurrence: None,
            scope: ScopeArg::Section,
            replace_all: false,
            expected_count: None,
            expected_hash: None,
        }
    }

    async fn run_replace(
        s: &EditantServer,
        replaces: Vec<ReplaceItem>,
        dry_run: bool,
    ) -> ReplaceTextResponse {
        s.replace_text(Parameters(ReplaceTextRequest { replaces, dry_run }))
            .await
            .unwrap()
            .0
    }

    // --- line endings: the writers change only the bytes they address ------------------------------

    fn raw(d: &tempfile::TempDir) -> Vec<u8> {
        std::fs::read(d.path().join("n.md")).unwrap()
    }

    const CRLF_NOTE: &str =
        "\u{feff}---\r\na: 1\r\n---\r\n# A\r\n\r\nthe qiuck fox\r\n\r\n# B\r\n\r\nkeep\r\n";

    #[tokio::test]
    async fn replace_text_keeps_crlf_and_bom_outside_the_edit() {
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), CRLF_NOTE).unwrap();
        let r = run_replace(&s, vec![replace_item("n.md", "qiuck", "quick")], false).await;
        assert!(r.ok, "{:?}", r.errors);
        assert_eq!(raw(&d), CRLF_NOTE.replace("qiuck", "quick").into_bytes());
    }

    #[tokio::test]
    async fn edit_sections_keeps_crlf_and_bom_outside_the_edit() {
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), CRLF_NOTE).unwrap();
        let req = serde_json::from_value(json!({"edits": [
            {"path": ["n.md"], "heading_path": ["A"], "operation": "replace", "scope": "body", "content": "new\n\n"}]}))
        .unwrap();
        let r = s.edit_sections(Parameters(req)).await.unwrap().0;
        assert!(r.ok, "{:?}", r.errors);
        assert_eq!(
            raw(&d),
            CRLF_NOTE
                .replace("the qiuck fox\r\n\r\n", "new\r\n\r\n")
                .into_bytes()
        );
    }

    #[tokio::test]
    async fn append_notes_keeps_the_crlf_and_the_bom_of_the_note() {
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), CRLF_NOTE).unwrap();
        let r = s
            .append_notes(Parameters(AppendNotesRequest {
                appends: vec![AppendInput {
                    path: "n.md".into(),
                    content: "# C\n\ntail\n".into(),
                    create_if_missing: false,
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(r.appended[0].appended, "{:?}", r.appended[0].error);
        let out = raw(&d);
        assert!(
            out.starts_with(CRLF_NOTE.as_bytes()),
            "the note's own bytes changed"
        );
        let added = &out[CRLF_NOTE.len()..];
        assert_eq!(
            added, b"# C\r\n\r\ntail\r\n",
            "the appended text must take the note's line endings"
        );
    }

    #[tokio::test]
    async fn apply_sections_keeps_crlf_and_bom_outside_the_edit() {
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), CRLF_NOTE).unwrap();
        let e = || item("n.md", "A", "new\n");
        let p = preview(&s, vec![e()]).await;
        assert!(p.ok, "{:?}", p.errors);
        let a = apply(&s, vec![e()], &p.token.unwrap()).await;
        assert!(a.ok, "{:?}", a.errors);
        let out = String::from_utf8(raw(&d)).unwrap();
        assert!(out.starts_with('\u{feff}'), "BOM lost");
        assert_eq!(
            out.matches('\n').count(),
            out.matches("\r\n").count(),
            "a bare LF was written"
        );
        assert!(
            out.contains("# B\r\n\r\nkeep\r\n"),
            "the other section changed"
        );
    }

    #[tokio::test]
    async fn edit_properties_keeps_crlf_and_bom_outside_the_edit() {
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), CRLF_NOTE).unwrap();
        let r = s
            .edit_properties(Parameters(EditPropertiesRequest {
                edits: vec![PropertyEdit {
                    path: "n.md".into(),
                    key: "b".into(),
                    value: Some(json!(2)),
                }],
            }))
            .await
            .unwrap()
            .0;
        assert!(r.ok, "{:?}", r.errors);
        let out = String::from_utf8(raw(&d)).unwrap();
        assert!(out.starts_with('\u{feff}'), "{out:?}");
        assert!(
            out.ends_with("# A\r\n\r\nthe qiuck fox\r\n\r\n# B\r\n\r\nkeep\r\n"),
            "{out:?}"
        );
        assert_eq!(
            out.matches('\n').count(),
            out.matches("\r\n").count(),
            "{out:?}"
        );
        assert!(out.contains("b: 2"));
    }

    #[tokio::test]
    async fn the_writers_refuse_a_note_with_mixed_endings_and_change_nothing() {
        let mixed = "# A\r\n\r\nthe qiuck fox\n\n# B\n\nkeep\n";
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), mixed).unwrap();
        let r = run_replace(&s, vec![replace_item("n.md", "qiuck", "quick")], false).await;
        assert!(!r.ok);
        assert_eq!(r.errors[0].code, "ENCODING");
        let req = serde_json::from_value(json!({"edits": [
            {"path": ["n.md"], "heading_path": ["B"], "operation": "replace", "scope": "body", "content": "z\n"}]}))
        .unwrap();
        let r = s.edit_sections(Parameters(req)).await.unwrap().0;
        assert_eq!(r.errors[0].code, "ENCODING");
        let r = s
            .edit_properties(Parameters(EditPropertiesRequest {
                edits: vec![PropertyEdit {
                    path: "n.md".into(),
                    key: "b".into(),
                    value: Some(json!(2)),
                }],
            }))
            .await
            .unwrap()
            .0;
        assert_eq!(r.errors[0].code, "ENCODING");
        assert_eq!(raw(&d), mixed.as_bytes());
    }

    #[tokio::test]
    async fn append_notes_adds_only_its_bytes_and_in_the_notes_ending() {
        let (d, s) = server(&[("n.md", "x")]);
        std::fs::write(d.path().join("n.md"), "\u{feff}# A\r\nline\r\n").unwrap();
        let r = s
            .append_notes(Parameters(
                serde_json::from_value(
                    json!({"appends": [{"path": ["n.md"], "content": "more\nand more\n"}]}),
                )
                .unwrap(),
            ))
            .await
            .unwrap()
            .0;
        assert!(r.appended[0].appended, "{:?}", r.appended[0].error);
        assert_eq!(
            raw(&d),
            "\u{feff}# A\r\nline\r\nmore\r\nand more\r\n".as_bytes()
        );
        // An LF note stays LF even when the appended text is CRLF.
        std::fs::write(d.path().join("n.md"), "# A\nline\n").unwrap();
        let r = s
            .append_notes(Parameters(
                serde_json::from_value(
                    json!({"appends": [{"path": ["n.md"], "content": "more\r\n"}]}),
                )
                .unwrap(),
            ))
            .await
            .unwrap()
            .0;
        assert!(r.appended[0].appended);
        assert_eq!(raw(&d), b"# A\nline\nmore\n");
    }

    #[tokio::test]
    async fn append_notes_refuses_mixed_endings_in_the_note_or_the_text() {
        let (d, s) = server(&[("n.md", "x")]);
        let mixed = "# A\r\nline\n";
        std::fs::write(d.path().join("n.md"), mixed).unwrap();
        for content in ["more\n", "a\r\nb\n"] {
            let r = s
                .append_notes(Parameters(
                    serde_json::from_value(
                        json!({"appends": [{"path": ["n.md"], "content": content}]}),
                    )
                    .unwrap(),
                ))
                .await
                .unwrap()
                .0;
            assert!(!r.appended[0].appended);
            assert_eq!(r.appended[0].error.as_ref().unwrap().code, "ENCODING");
        }
        assert_eq!(raw(&d), mixed.as_bytes());
        std::fs::write(d.path().join("n.md"), "# A\n").unwrap();
        let r = s
            .append_notes(Parameters(
                serde_json::from_value(
                    json!({"appends": [{"path": ["n.md"], "content": "a\r\nb\n"}]}),
                )
                .unwrap(),
            ))
            .await
            .unwrap()
            .0;
        assert_eq!(r.appended[0].error.as_ref().unwrap().code, "ENCODING");
    }

    #[tokio::test]
    async fn create_notes_keeps_the_content_ending_and_bom_and_refuses_mixed() {
        let (d, s) = server(&[("a.md", "x")]);
        let make = |content: &str| {
            serde_json::from_value(json!({"notes": [
                {"path": ["n.md"], "content": content, "frontmatter": {"k": 1}}], "overwrite": true}))
            .unwrap()
        };
        let r = s
            .create_notes(Parameters(make("# A\r\nbody\r\n")))
            .await
            .unwrap()
            .0;
        assert!(r.created[0].created, "{:?}", r.created[0].error);
        assert_eq!(raw(&d), b"---\r\nk: 1\r\n---\r\n# A\r\nbody\r\n");
        let r = s
            .create_notes(Parameters(make("# A\nbody\n")))
            .await
            .unwrap()
            .0;
        assert!(r.created[0].created);
        assert_eq!(raw(&d), b"---\nk: 1\n---\n# A\nbody\n");
        let r = s
            .create_notes(Parameters(make("# A\r\nbody\n")))
            .await
            .unwrap()
            .0;
        assert!(!r.created[0].created);
        assert_eq!(r.created[0].error.as_ref().unwrap().code, "ENCODING");
    }

    #[tokio::test]
    async fn replace_text_fixes_a_typo_and_reports_the_new_line() {
        let (_d, s) = server(&[("n.md", "# A\nthe qiuck fox\n")]);
        let r = run_replace(&s, vec![replace_item("n.md", "qiuck", "quick")], false).await;
        assert!(r.ok, "{:?}", r.errors);
        assert_eq!(r.applied[0].replaced, 1);
        assert_eq!(r.applied[0].hits[0].line, 2);
        assert_eq!(r.applied[0].hits[0].text, "the quick fox");
        assert_eq!(s.vault().read_note("n.md").unwrap(), "# A\nthe quick fox\n");
    }

    #[tokio::test]
    async fn replace_text_rejects_the_whole_batch_on_one_bad_item() {
        let (_d, s) = server(&[("a.md", "one\n"), ("b.md", "two two\n")]);
        let r = run_replace(
            &s,
            vec![
                replace_item("a.md", "one", "ONE"),
                replace_item("b.md", "two", "TWO"),
            ],
            false,
        )
        .await;
        assert!(!r.ok);
        assert_eq!(r.errors[0].code, "AMBIGUOUS");
        assert_eq!(r.errors[0].index, Some(1));
        // The healthy item's note is untouched too.
        assert_eq!(s.vault().read_note("a.md").unwrap(), "one\n");
    }

    #[tokio::test]
    async fn replace_text_dry_run_reports_without_writing() {
        let (_d, s) = server(&[("n.md", "cat\ncat\n")]);
        let item = ReplaceItem {
            replace_all: true,
            ..replace_item("n.md", "cat", "dog")
        };
        let r = run_replace(&s, vec![item], true).await;
        assert!(r.ok, "{:?}", r.errors);
        assert!(r.dry_run);
        assert_eq!(r.applied[0].replaced, 2);
        assert_eq!(s.vault().read_note("n.md").unwrap(), "cat\ncat\n");
    }

    #[tokio::test]
    async fn replace_text_caps_and_truncates_the_reported_hits() {
        let long = "y".repeat(MAX_HIT_BYTES + 50);
        let body = format!("tpyo {long}\n").repeat(MAX_HITS + 3);
        let (_d, s) = server(&[("n.md", &body)]);
        let item = ReplaceItem {
            replace_all: true,
            ..replace_item("n.md", "tpyo", "typo")
        };
        let r = run_replace(&s, vec![item], false).await;
        assert!(r.ok, "{:?}", r.errors);
        assert_eq!(r.applied[0].replaced, MAX_HITS + 3);
        assert_eq!(r.applied[0].hits.len(), MAX_HITS);
        let text = &r.applied[0].hits[0].text;
        assert!(
            text.len() <= MAX_HIT_BYTES + 3,
            "hit text not truncated: {}",
            text.len()
        );
        assert!(text.ends_with('…'), "truncated hit must be marked: {text}");
    }

    #[tokio::test]
    async fn replace_text_scoped_to_a_section_leaves_the_rest_alone() {
        let (_d, s) = server(&[("n.md", "# A\nterm\n# B\nterm\n")]);
        let item = ReplaceItem {
            heading_path: vec!["B".into()],
            ..replace_item("n.md", "term", "TERM")
        };
        let r = run_replace(&s, vec![item], false).await;
        assert!(r.ok, "{:?}", r.errors);
        assert_eq!(
            s.vault().read_note("n.md").unwrap(),
            "# A\nterm\n# B\nTERM\n"
        );
    }

    #[tokio::test]
    async fn a_separator_inside_a_segment_is_rejected_and_creates_nothing() {
        // ADR-0029: the incident this decision answers — a title holding '/'
        // used to become a folder and a half-named note.
        let (_d, s) = server(&[]);
        let r = s
            .create_notes(Parameters(CreateNotesRequest {
                notes: vec![NoteInput {
                    path: VaultPath(vec!["research".into(), "I/O terms.md".into()]),
                    content: Some("x".into()),
                    frontmatter: None,
                    base: None,
                }],
                overwrite: false,
            }))
            .await
            .unwrap()
            .0;
        assert!(!r.created[0].created);
        let e = r.created[0].error.as_ref().unwrap();
        assert_eq!(e.code, "SEGMENT");
        assert!(e.message.contains("I/O terms.md"), "{}", e.message);
        assert!(
            !s.vault().exists("research").unwrap(),
            "no folder was split off"
        );
    }

    // --- preview_sections / apply_sections over the real handlers ----------------------------------------

    fn item(path: &str, heading: &str, content: &str) -> EditItem {
        EditItem {
            path: path.into(),
            heading_path: vec![heading.into()],
            occurrence: None,
            operation: OperationArg::Replace,
            scope: ScopeArg::Body,
            content: Some(content.into()),
            new_heading: None,
            destination: None,
            expected_hash: None,
        }
    }

    async fn preview(s: &EditantServer, edits: Vec<EditItem>) -> PreviewSectionsResponse {
        s.preview_sections(Parameters(PreviewSectionsRequest { edits }))
            .await
            .unwrap()
            .0
    }

    async fn apply(s: &EditantServer, edits: Vec<EditItem>, token: &str) -> ApplySectionsResponse {
        s.apply_sections(Parameters(ApplySectionsRequest {
            edits,
            token: token.into(),
        }))
        .await
        .unwrap()
        .0
    }

    #[tokio::test]
    async fn preview_writes_nothing_and_apply_writes_exactly_the_preview() {
        let (_d, s) = server(&[("a.md", "# A\nold\n")]);
        let p = preview(&s, vec![item("a.md", "A", "new")]).await;
        assert!(p.ok, "{:?}", p.errors);
        assert_eq!(p.diff.as_deref(), Some("-old\n+new\n"));
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nold\n");
        let token = p.token.unwrap();
        let a = apply(&s, vec![item("a.md", "A", "new")], &token).await;
        assert!(a.ok, "{:?}", a.errors);
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nnew\n");
        // Without a ledger directory, no ledger is created.
        assert!(!s.vault().ledger_enabled());
    }

    #[tokio::test]
    async fn an_edit_in_a_vault_without_an_analysant_directory_creates_none_and_keeps_no_ledger() {
        let (d, s) = server(&[("a.md", "# A\nold\n")]);
        let p = preview(&s, vec![item("a.md", "A", "new")]).await;
        assert!(p.ok, "{:?}", p.errors);
        let token = p.token.unwrap();
        assert!(apply(&s, vec![item("a.md", "A", "new")], &token).await.ok);
        assert!(
            !d.path().join(".analysant").exists(),
            "an edit must not create .analysant/"
        );
    }

    #[tokio::test]
    async fn apply_is_stale_with_a_reason_when_the_note_changed_and_writes_nothing() {
        let (_d, s) = server(&[("a.md", "# A\nold\n")]);
        let token = preview(&s, vec![item("a.md", "A", "new")])
            .await
            .token
            .unwrap();
        s.vault()
            .write_atomic("a.md", b"# A\nsomeone else\n")
            .unwrap();
        let a = apply(&s, vec![item("a.md", "A", "new")], &token).await;
        assert!(!a.ok);
        assert_eq!(a.errors[0].code, "STALE");
        assert!(
            a.errors[0].message.contains("changed since the preview"),
            "{}",
            a.errors[0].message
        );
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nsomeone else\n");
    }

    #[tokio::test]
    async fn apply_refuses_other_edits_than_the_previewed_ones_and_a_made_up_token() {
        let (_d, s) = server(&[("a.md", "# A\nold\n")]);
        let token = preview(&s, vec![item("a.md", "A", "new")])
            .await
            .token
            .unwrap();
        let other = apply(&s, vec![item("a.md", "A", "evil")], &token).await;
        assert_eq!(other.errors[0].code, "STALE");
        let fake = apply(&s, vec![item("a.md", "A", "new")], "pv1-00").await;
        assert_eq!(fake.errors[0].code, "STALE");
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nold\n");
    }

    #[tokio::test]
    async fn apply_takes_one_note_only_and_writes_nothing_for_two() {
        let (d, s) = server(&[("a.md", "# A\nx\n"), ("b.md", "# A\ny\n")]);
        let p = preview(&s, vec![item("a.md", "A", "1")]).await;
        assert!(p.ok, "{:?}", p.errors);
        let token = p.token.unwrap();
        let a = apply(
            &s,
            vec![item("a.md", "A", "1"), item("b.md", "A", "2")],
            &token,
        )
        .await;
        assert!(!a.ok, "two notes are refused");
        assert!(!a.errors.is_empty());
        assert_eq!(s.vault().read_note("a.md").unwrap(), "# A\nx\n");
        assert_eq!(s.vault().read_note("b.md").unwrap(), "# A\ny\n");
        assert!(
            !d.path().join(".analysant").exists(),
            "a refused apply creates nothing"
        );
    }

    #[tokio::test]
    async fn preview_takes_one_note_only() {
        // Both notes have a heading "A", so without the one-note rule this preview would succeed.
        let (_d, s) = server(&[("a.md", "# A\nx\n"), ("b.md", "# A\ny\n")]);
        let p = preview(&s, vec![item("a.md", "A", "1"), item("b.md", "A", "2")]).await;
        assert!(!p.ok);
        assert_eq!(p.errors[0].index, Some(1));
        assert!(p.token.is_none());
    }

    #[tokio::test]
    async fn in_an_analysant_project_the_ledger_is_written_with_the_note() {
        let list = "# N\n\n## Run\n\n- The service reads every note from the vault directory before it starts answering any request.\n";
        let (d, s) = server(&[("n.md", list)]);
        std::fs::create_dir(d.path().join(".analysant")).unwrap();
        assert!(s.vault().ledger_enabled());
        let edit = item(
            "n.md",
            "Run",
            "- The service reads every note from the vault directory before it starts answering any client request.\n",
        );
        let p = preview(&s, vec![edit]).await;
        assert!(p.ok, "{:?}", p.errors);
        assert!(p.ledger_lines_added.unwrap() > 0);
        let token = p.token.unwrap();
        let edit = item(
            "n.md",
            "Run",
            "- The service reads every note from the vault directory before it starts answering any client request.\n",
        );
        assert!(apply(&s, vec![edit], &token).await.ok);
        let ledger = std::fs::read_to_string(d.path().join(".analysant/ledger.jsonl")).unwrap();
        assert!(ledger.contains("any client request"), "{ledger}");
        // The ledger changed behind the token: stale, note untouched.
        let again = item(
            "n.md",
            "Run",
            "- Another quite different claim about something else entirely here.\n",
        );
        let tok2 = preview(
            &s,
            vec![item(
                "n.md",
                "Run",
                "- Another quite different claim about something else entirely here.\n",
            )],
        )
        .await
        .token
        .unwrap();
        std::fs::write(d.path().join(".analysant/ledger.jsonl"), "").unwrap();
        let stale = apply(&s, vec![again], &tok2).await;
        assert_eq!(stale.errors[0].code, "STALE");
    }
}
