//! Bruno OpenCollection v1.0.0 YAML import (ADR-0011 amendment, Phase 2).
//!
//! A Bruno collection is a directory tree of YAML files: the root holds
//! `opencollection.yml`, subfolders hold `folder.yml`, and every request is
//! its own `.yml`. The import walks the tree with bounded reads, maps
//! directories to collection folders, and saves each enabled request through
//! [`CollectionStore`] into the global XDG store. Nothing is ever written
//! inside the imported directory.
//!
//! Header, param, and body values are credentials. Warnings name files and
//! rules only; they never echo a value from the collection.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use indexmap::IndexMap;
use serde::Deserialize;

use super::{Collection, CollectionStore, url_has_embedded_credentials};
use crate::core::constants::{
    DEFAULT_METHOD, MAX_COLLECTION_ENTRIES, MAX_COLLECTION_ENTRY_BYTES, MAX_COLLECTION_TOTAL_BYTES,
};

/// Marker file that identifies a Bruno OpenCollection root.
const MARKER_FILE: &str = "opencollection.yml";
/// Directories skipped at any depth: VCS and dependency trees.
const SKIPPED_DIRS: [&str; 2] = [".git", "node_modules"];
/// Bruno metadata files, never requests.
const SKIPPED_FILES: [&str; 2] = [MARKER_FILE, "folder.yml"];
/// Recursion cap; a deeper tree is not a Bruno collection.
const MAX_DEPTH: usize = 32;
/// Longest folder-name segment kept.
const MAX_FOLDER_SEGMENT: usize = 48;
/// Longest request-id stem kept before a de-duplication suffix.
const MAX_ID_LEN: usize = 48;

/// Outcome of one directory import.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BrunoImportReport {
    /// Requests saved through the store.
    pub imported: usize,
    /// Request-like files that were rejected or unsupported.
    pub skipped: usize,
    /// Human-readable, value-free warning lines.
    pub warnings: Vec<String>,
}

/// Import every Bruno request under `root` into `store`.
///
/// Errors when `root` is not a Bruno collection, when the tree exceeds
/// [`MAX_COLLECTION_ENTRIES`] request files, when the aggregate read exceeds
/// [`MAX_COLLECTION_TOTAL_BYTES`], or when a request cannot be saved.
pub fn import_bruno_dir(
    root: &Path,
    store: &CollectionStore,
) -> std::io::Result<BrunoImportReport> {
    if !root.is_dir() {
        return Err(invalid_input(format!(
            "Bruno import root is not a directory: {}",
            root.display()
        )));
    }
    if !root.join(MARKER_FILE).is_file() {
        return Err(invalid_input(format!(
            "not a Bruno OpenCollection directory (missing {MARKER_FILE}): {}",
            root.display()
        )));
    }

    let mut walked = Walked::default();
    walk(root, 0, &mut walked)?;
    walked.files.sort();
    walked.skipped.sort();
    if walked.files.len() + walked.skipped.len() > MAX_COLLECTION_ENTRIES {
        return Err(invalid_data(format!(
            "Bruno collection exceeds the {MAX_COLLECTION_ENTRIES}-entry import limit"
        )));
    }

    let mut report = BrunoImportReport::default();
    for path in walked.skipped {
        report.skipped += 1;
        report.warnings.push(format!(
            "skipped non-regular file: {}",
            relative(root, &path)
        ));
    }

    let mut total_bytes: u64 = 0;
    let mut used_ids: HashSet<String> = HashSet::new();
    for path in walked.files {
        let relative_path = relative(root, &path);
        let bytes = match read_bounded(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::InvalidData => {
                report.skipped += 1;
                report
                    .warnings
                    .push(format!("skipped oversized file: {relative_path}"));
                continue;
            }
            Err(_) => {
                report.skipped += 1;
                report
                    .warnings
                    .push(format!("skipped unreadable file: {relative_path}"));
                continue;
            }
        };
        total_bytes = total_bytes.saturating_add(bytes.len() as u64);
        if total_bytes > MAX_COLLECTION_TOTAL_BYTES {
            return Err(invalid_data(format!(
                "Bruno collection exceeds the {MAX_COLLECTION_TOTAL_BYTES}-byte import limit"
            )));
        }
        import_file(root, &path, &bytes, store, &mut used_ids, &mut report)?;
    }
    Ok(report)
}

/// Return the first YAML anchor/alias token (`&name` / `*name`) outside
/// quotes and comments.
///
/// serde_yaml_ng resolves aliases during parsing and has no expansion budget,
/// so a small billion-laughs document can exhaust host memory. Bruno files do
/// not need anchors. A plain scalar such as `http://x?a=1&b=2` is not a token
/// start and stays accepted; an unquoted scalar that begins with `*` or `&`
/// is rejected (documented false positive, re-quote it).
fn first_yaml_alias(text: &str) -> Option<char> {
    for line in text.lines() {
        let mut quote: Option<char> = None;
        let mut escaped = false;
        for (i, c) in line.char_indices() {
            if let Some(q) = quote {
                if escaped {
                    escaped = false;
                } else if c == '\\' && q == '"' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
                continue;
            }
            match c {
                '"' | '\'' => quote = Some(c),
                '#' if line[..i].chars().last().is_none_or(char::is_whitespace) => break,
                '&' | '*' => {
                    // Immediately preceding char, not the last non-space
                    // one: a tag (`!!str *a`) sits between space and alias.
                    let token_start = line[..i]
                        .chars()
                        .last()
                        .is_none_or(|p| matches!(p, ' ' | '\t' | '[' | '{' | ',' | ':' | '-'));
                    let next = line[i + c.len_utf8()..].chars().next();
                    if token_start
                        && next.is_some_and(|n| !n.is_whitespace() && n != '&' && n != '*')
                    {
                        return Some(c);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Import one parsed request file; every rejection is counted and warned.
fn import_file(
    root: &Path,
    path: &Path,
    bytes: &[u8],
    store: &CollectionStore,
    used_ids: &mut HashSet<String>,
    report: &mut BrunoImportReport,
) -> std::io::Result<()> {
    let relative_path = relative(root, path);
    let Ok(text) = std::str::from_utf8(bytes) else {
        report.skipped += 1;
        report
            .warnings
            .push(format!("skipped non-UTF-8 file: {relative_path}"));
        return Ok(());
    };
    // Anchor expansion is exponential in input size (billion laughs), and
    // serde_yaml_ng resolves aliases while parsing: the cap must run first.
    if let Some(token) = first_yaml_alias(text) {
        report.skipped += 1;
        report.warnings.push(format!(
            "skipped YAML with an anchor/alias ('{token}'): {relative_path}"
        ));
        return Ok(());
    }
    let Ok(file) = serde_yaml_ng::from_str::<BrunoFile>(text) else {
        report.skipped += 1;
        report
            .warnings
            .push(format!("skipped unreadable YAML: {relative_path}"));
        return Ok(());
    };

    let kind = file.info.kind.as_deref().unwrap_or("http");
    if !kind.eq_ignore_ascii_case("http") {
        report.skipped += 1;
        report
            .warnings
            .push(format!("skipped non-http request: {relative_path}"));
        return Ok(());
    }
    let Some(http) = file.http else {
        report.skipped += 1;
        report.warnings.push(format!(
            "skipped file without an http request: {relative_path}"
        ));
        return Ok(());
    };

    let mut url = http.url.unwrap_or_default().trim().to_string();
    if url.is_empty() {
        report.skipped += 1;
        report
            .warnings
            .push(format!("skipped request without a URL: {relative_path}"));
        return Ok(());
    }

    let method = http
        .method
        .filter(|method| !method.trim().is_empty())
        .map(|method| method.trim().to_ascii_uppercase())
        .unwrap_or_else(|| DEFAULT_METHOD.to_string());

    let mut headers: IndexMap<String, String> = IndexMap::new();
    for header in http.headers.unwrap_or_default() {
        if header.disabled == Some(true) {
            continue;
        }
        let name = header.name.trim();
        if name.is_empty() {
            continue;
        }
        let value = header.value.as_ref().map(scalar_text).unwrap_or_default();
        headers.entry(name.to_string()).or_insert(value);
    }

    for param in http.params.unwrap_or_default() {
        if param.disabled == Some(true) {
            continue;
        }
        let name = param.name.trim();
        if name.is_empty() {
            continue;
        }
        let value = param.value.as_ref().map(scalar_text).unwrap_or_default();
        match param.kind.as_deref().unwrap_or("query") {
            "query" => url = append_query(&url, name, &value),
            "path" => url = replace_path_param(&url, name, &value),
            _ => {}
        }
    }

    let body = http.body.and_then(|body| {
        let kind = body.kind.as_deref().unwrap_or("json").to_ascii_lowercase();
        if kind == "none" {
            return None;
        }
        let data = body.data?;
        let text = body_text(&kind, &data);
        (!text.is_empty()).then_some(text)
    });

    let name = if file.info.name.trim().is_empty() {
        path.file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        file.info.name
    };
    let id = unique_id(&name, used_ids);
    let folder = folder_for(root, path);

    let mut collection = Collection::new(&id);
    collection.url = url;
    collection.method = method;
    collection.headers = headers;
    collection.body = body;
    collection.folder = folder;
    store
        .save(&collection)
        .map_err(|err| std::io::Error::new(err.kind(), "failed to save imported request"))?;

    if url_has_embedded_credentials(&collection.url) {
        report.warnings.push(format!(
            "URL embeds credentials and stays on disk: {relative_path}"
        ));
    }
    report.imported += 1;
    Ok(())
}

/// Append one enabled query parameter, keeping `{{var}}` text verbatim.
fn append_query(url: &str, name: &str, value: &str) -> String {
    let (base, fragment) = match url.split_once('#') {
        Some((base, fragment)) => (base, Some(fragment)),
        None => (url, None),
    };
    let mut out = base.trim_end_matches(['?', '&']).to_string();
    out.push(if out.contains('?') { '&' } else { '?' });
    out.push_str(name);
    if !value.is_empty() {
        out.push('=');
        out.push_str(value);
    }
    if let Some(fragment) = fragment {
        out.push('#');
        out.push_str(fragment);
    }
    out
}

/// Replace `:name` / `{name}` path placeholders, never inside `{{var}}`.
fn replace_path_param(url: &str, name: &str, value: &str) -> String {
    let split = url.find(['?', '#']).unwrap_or(url.len());
    let (path, rest) = url.split_at(split);
    let braced = format!("{{{name}}}");
    let colon = format!(":{name}");

    let mut out = String::with_capacity(path.len());
    let mut remaining = path;
    while let Some(index) = remaining.find(&braced) {
        out.push_str(&remaining[..index]);
        let before_doubled = out.ends_with('{');
        let after_doubled = remaining[index + braced.len()..].starts_with('}');
        if before_doubled || after_doubled {
            out.push_str(&braced);
        } else {
            out.push_str(value);
        }
        remaining = &remaining[index + braced.len()..];
    }
    out.push_str(remaining);

    let mut replaced = String::with_capacity(out.len());
    let mut remaining = out.as_str();
    while let Some(index) = remaining.find(&colon) {
        replaced.push_str(&remaining[..index]);
        let after = &remaining[index + colon.len()..];
        if after.is_empty() || after.starts_with('/') {
            replaced.push_str(value);
        } else {
            replaced.push_str(&colon);
        }
        remaining = after;
    }
    replaced.push_str(remaining);
    replaced.push_str(rest);
    replaced
}

/// Body text from a scalar or a structured YAML value.
fn body_text(kind: &str, data: &serde_yaml_ng::Value) -> String {
    match data {
        serde_yaml_ng::Value::Null => String::new(),
        serde_yaml_ng::Value::String(text) => text.clone(),
        serde_yaml_ng::Value::Sequence(items) if kind == "form-urlencoded" => items
            .iter()
            .filter_map(|item| {
                let map = item.as_mapping()?;
                let mut name = None;
                let mut value = String::new();
                for (key, entry) in map {
                    match key.as_str() {
                        Some("name") => name = entry.as_str().map(str::to_string),
                        Some("value") => value = scalar_text(entry),
                        _ => {}
                    }
                }
                name.map(|name| format!("{name}={value}"))
            })
            .collect::<Vec<_>>()
            .join("&"),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

/// Text of a YAML scalar; compound values are empty here.
fn scalar_text(value: &serde_yaml_ng::Value) -> String {
    match value {
        serde_yaml_ng::Value::Null => String::new(),
        serde_yaml_ng::Value::Bool(flag) => flag.to_string(),
        serde_yaml_ng::Value::Number(number) => number.to_string(),
        serde_yaml_ng::Value::String(text) => text.clone(),
        _ => String::new(),
    }
}

/// Folder path relative to the root, one sanitized segment per directory.
fn folder_for(root: &Path, file: &Path) -> Option<String> {
    let relative_dir = file.parent()?.strip_prefix(root).ok()?;
    let mut segments = Vec::new();
    for component in relative_dir.components() {
        if let Component::Normal(name) = component {
            let segment = sanitize_folder(&name.to_string_lossy());
            if !segment.is_empty() {
                segments.push(segment);
            }
        }
    }
    (!segments.is_empty()).then(|| segments.join("/"))
}

/// Keep a folder segment printable and bounded.
fn sanitize_folder(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | ' ') {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches([' ', '-'])
        .chars()
        .take(MAX_FOLDER_SEGMENT)
        .collect()
}

/// Keep a request id safe for the store and unique within one import.
fn unique_id(raw: &str, used: &mut HashSet<String>) -> String {
    let base = sanitize_id(raw);
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2u32;
    loop {
        let tail = format!("-{suffix}");
        let mut head = base.clone();
        head.truncate(MAX_ID_LEN.saturating_sub(tail.len()));
        while head.ends_with('-') || head.ends_with('_') {
            head.pop();
        }
        if head.is_empty() {
            head.push_str("request");
        }
        let candidate = format!("{head}{tail}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// `[A-Za-z0-9_-]`, non-empty, bounded. Mirrors the TUI naming rule without
/// depending upward on it.
fn sanitize_id(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    while out.starts_with('-') || out.starts_with('_') {
        out.remove(0);
    }
    while out.ends_with('-') || out.ends_with('_') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("request");
    }
    out.truncate(MAX_ID_LEN);
    out
}

/// Read at most one collection entry's bytes.
fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    file.take(MAX_COLLECTION_ENTRY_BYTES.saturating_add(1))
        .read_to_end(&mut buf)?;
    if buf.len() as u64 > MAX_COLLECTION_ENTRY_BYTES {
        return Err(invalid_data("file exceeds the per-entry size limit"));
    }
    Ok(buf)
}

/// Request-like files and non-regular YAML entries found by the walk.
#[derive(Debug, Default)]
struct Walked {
    files: Vec<PathBuf>,
    skipped: Vec<PathBuf>,
}

/// Walk `dir` recursively, never following symlinks.
fn walk(dir: &Path, depth: usize, walked: &mut Walked) -> std::io::Result<()> {
    if depth > MAX_DEPTH {
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let file_type = entry.file_type()?;
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if file_type.is_dir() {
            if !SKIPPED_DIRS.contains(&name.as_ref()) {
                walk(&path, depth + 1, walked)?;
            }
            continue;
        }
        if !is_yaml(&path) || SKIPPED_FILES.contains(&name.as_ref()) {
            continue;
        }
        if file_type.is_file() {
            walked.files.push(path);
        } else {
            // Symlinks, FIFOs, sockets, and devices are never read.
            walked.skipped.push(path);
        }
        if walked.files.len() + walked.skipped.len() > MAX_COLLECTION_ENTRIES {
            return Err(invalid_data(format!(
                "Bruno collection exceeds the {MAX_COLLECTION_ENTRIES}-entry import limit"
            )));
        }
    }
    Ok(())
}

/// Whether `path` has a `.yml` / `.yaml` extension.
fn is_yaml(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("yml") || extension.eq_ignore_ascii_case("yaml")
        })
}

/// Path relative to the import root for value-free warnings.
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

fn invalid_input(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidInput, message.into())
}

fn invalid_data(message: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, message.into())
}

#[derive(Debug, Default, Deserialize)]
struct BrunoFile {
    #[serde(default)]
    info: BrunoInfo,
    #[serde(default)]
    http: Option<BrunoHttp>,
}

#[derive(Debug, Default, Deserialize)]
struct BrunoInfo {
    #[serde(default)]
    name: String,
    #[serde(rename = "type", default)]
    kind: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct BrunoHttp {
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    headers: Option<Vec<BrunoField>>,
    #[serde(default)]
    params: Option<Vec<BrunoParam>>,
    #[serde(default)]
    body: Option<BrunoBody>,
}

#[derive(Debug, Default, Deserialize)]
struct BrunoField {
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: Option<serde_yaml_ng::Value>,
    #[serde(default)]
    disabled: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct BrunoParam {
    #[serde(default)]
    name: String,
    #[serde(default)]
    value: Option<serde_yaml_ng::Value>,
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    disabled: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
struct BrunoBody {
    #[serde(rename = "type", default)]
    kind: Option<String>,
    #[serde(default)]
    data: Option<serde_yaml_ng::Value>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, text).expect("write fixture");
    }

    fn marker(root: &Path) {
        write(
            &root.join("opencollection.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: auth\n",
        );
    }

    fn store(root: &Path) -> CollectionStore {
        CollectionStore::new(root.join("store"))
    }

    fn find<'a>(entries: &'a [Collection], id: &str) -> &'a Collection {
        entries
            .iter()
            .find(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("missing collection {id}"))
    }

    const GET_REQUEST: &str = r#"
info:
  name: list-api-keys
  type: http
  seq: 6
http:
  method: GET
  url: '{{local_url}}/api/admin/v3/customers/sample-customer-id/api-keys'
  headers:
  - name: Authorization
    value: Bearer {{access_token}}
  - name: Authorization
    value: Bearer {{root_access_token}}
    disabled: true
  params:
  - name: include_deleted
    value: 'true'
    type: query
  - name: ignored
    value: nope
    type: query
    disabled: true
settings:
  timeout: 0
docs: "never imported"
"#;

    #[test]
    fn imports_real_shape_tree_and_skips_metadata_and_git() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("bruno");
        std::fs::create_dir_all(&root).expect("mkdir");
        marker(&root);
        write(
            &root.join("customers/folder.yml"),
            "info:\n  name: customers\n  type: folder\n",
        );
        write(&root.join("customers/list-api-keys.yml"), GET_REQUEST);
        write(
            &root.join("customers/create-customer.yml"),
            r#"
info:
  name: create-customer
  type: http
http:
  method: POST
  url: '{{local_url}}/api/admin/v3/customers'
  headers:
  - name: Content-Type
    value: application/json
  body:
    type: json
    data: |-
      {"name": "Acme"}
"#,
        );
        // A valid request in a skipped VCS directory must never import.
        write(
            &root.join(".git/trap.yml"),
            "info:\n  name: trap\nhttp:\n  url: http://127.0.0.1/trap\n",
        );

        let store = CollectionStore::new(dir.path().join("store"));
        let report = import_bruno_dir(&root, &store).expect("import");
        assert_eq!(report.imported, 2);
        assert_eq!(report.skipped, 0, "{:?}", report.warnings);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);

        let entries = store.list();
        assert_eq!(entries.len(), 2);
        let get = find(&entries, "list-api-keys");
        assert_eq!(
            get.url,
            "{{local_url}}/api/admin/v3/customers/sample-customer-id/api-keys?include_deleted=true"
        );
        assert_eq!(get.method, "GET");
        assert_eq!(get.folder.as_deref(), Some("customers"));
        assert_eq!(
            get.headers.get("Authorization").map(String::as_str),
            Some("Bearer {{access_token}}"),
            "the disabled duplicate is skipped and the first value wins"
        );
        let post = find(&entries, "create-customer");
        assert_eq!(post.method, "POST");
        assert_eq!(post.body.as_deref(), Some("{\"name\": \"Acme\"}"));

        // Nothing is written inside the imported tree.
        fn has_toml(dir: &Path) -> bool {
            std::fs::read_dir(dir)
                .expect("read dir")
                .flatten()
                .any(|entry| {
                    let path = entry.path();
                    if path.is_dir() {
                        has_toml(&path)
                    } else {
                        path.extension().and_then(|ext| ext.to_str()) == Some("toml")
                    }
                })
        }
        assert!(!has_toml(&root), "the import must not write into root");
        assert!(root.join(".git/trap.yml").is_file());
    }

    #[test]
    fn oversized_and_non_regular_yaml_are_skipped() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        marker(root);
        let valid = root.join("valid.yml");
        write(
            &valid,
            "info:\n  name: valid\nhttp:\n  method: GET\n  url: http://127.0.0.1:9/v\n",
        );
        let mut huge = String::from("info:\n  name: big\nhttp:\n  url: http://127.0.0.1:9/b\n# ");
        huge.push_str(&"a".repeat(MAX_COLLECTION_ENTRY_BYTES as usize));
        huge.push_str("SUPERSECRET");
        write(&root.join("big.yml"), &huge);

        #[cfg(unix)]
        std::os::unix::fs::symlink(&valid, root.join("link.yml")).expect("symlink");

        let store = store(root);
        let report = import_bruno_dir(root, &store).expect("import");
        assert_eq!(report.imported, 1);
        #[cfg(unix)]
        assert_eq!(report.skipped, 2);
        #[cfg(not(unix))]
        assert_eq!(report.skipped, 1);
        let warnings = report.warnings.join("\n");
        assert!(warnings.contains("oversized"), "{warnings}");
        #[cfg(unix)]
        assert!(warnings.contains("non-regular"), "{warnings}");
        assert!(!warnings.contains("SUPERSECRET"), "{warnings}");
    }

    #[test]
    fn entry_limit_is_enforced() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        marker(root);
        for index in 0..=MAX_COLLECTION_ENTRIES {
            write(
                &root.join(format!("r{index}.yml")),
                "info:\n  name: r\nhttp:\n  url: http://127.0.0.1:9/x\n",
            );
        }
        let err = import_bruno_dir(root, &store(root)).expect_err("entry limit");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(err.to_string().contains("entry"), "{err}");
    }

    #[test]
    fn warnings_never_echo_credentials() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        marker(root);
        write(
            &root.join("secret.yml"),
            r#"
info:
  name: secret
  type: http
http:
  url: 'http://u53r:p4ssw0rd@127.0.0.1:9/x'
  headers:
  - name: Authorization
    value: Bearer TOPSECRETVALUE
"#,
        );
        write(
            &root.join("graphql.yml"),
            "info:\n  name: graphql\n  type: graphql\nhttp:\n  url: http://127.0.0.1/g\n",
        );

        let store = store(root);
        let report = import_bruno_dir(root, &store).expect("import");
        assert_eq!(report.imported, 1);
        assert_eq!(report.skipped, 1);
        let warnings = report.warnings.join("\n");
        assert!(warnings.contains("credentials"), "{warnings}");
        assert!(warnings.contains("non-http"), "{warnings}");
        for secret in ["u53r", "p4ssw0rd", "TOPSECRETVALUE", "http://"] {
            assert!(!warnings.contains(secret), "leaked {secret}: {warnings}");
        }
    }

    #[test]
    fn path_and_query_params_map_without_breaking_templates() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        marker(root);
        write(
            &root.join("keys.yml"),
            r#"
info:
  name: keys
http:
  url: '{{local_url}}/api/customers/:customer_id/keys/{key_id}?keep=1'
  params:
  - name: customer_id
    value: '{{customer_id}}'
    type: path
  - name: key_id
    value: K-1
    type: path
  - name: flavor
    value: green
    type: query
"#,
        );

        let store = store(root);
        import_bruno_dir(root, &store).expect("import");
        let entries = store.list();
        let entry = find(&entries, "keys");
        assert_eq!(
            entry.url,
            "{{local_url}}/api/customers/{{customer_id}}/keys/K-1?keep=1&flavor=green"
        );
    }

    #[test]
    fn duplicate_names_across_folders_get_unique_ids() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        marker(root);
        for folder in ["one", "two"] {
            write(
                &root.join(folder).join("login.yml"),
                "info:\n  name: login\nhttp:\n  url: http://127.0.0.1:9/login\n",
            );
        }

        let store = store(root);
        let report = import_bruno_dir(root, &store).expect("import");
        assert_eq!(report.imported, 2);
        let ids: Vec<String> = store.list().into_iter().map(|entry| entry.id).collect();
        assert!(ids.contains(&"login".to_string()), "{ids:?}");
        assert!(ids.contains(&"login-2".to_string()), "{ids:?}");
    }

    #[test]
    fn a_directory_without_the_marker_is_rejected() {
        let dir = tempfile::tempdir().expect("temp dir");
        let err = import_bruno_dir(dir.path(), &store(dir.path())).expect_err("no marker");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    }

    #[test]
    fn yaml_anchors_and_aliases_are_rejected_before_parsing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("bruno");
        std::fs::create_dir_all(&root).expect("mkdir");
        marker(&root);
        write(
            &root.join("bomb.yml"),
            r#"
info:
  name: bomb
  type: http
http:
  method: GET
  url: 'http://example.test/x'
  headers:
  - name: X-A
    value: !!str &a v
  - name: X-B
    value: !!str *a
"#,
        );
        let store = store(&root);
        let report = import_bruno_dir(&root, &store).expect("import");
        assert_eq!(report.imported, 0);
        assert!(
            report.warnings.iter().any(|w| w.contains("anchor/alias")),
            "{:?}",
            report.warnings
        );
        assert!(store.list().is_empty());
    }

    #[test]
    fn an_ampersand_in_a_url_query_is_not_an_alias() {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path().join("bruno");
        std::fs::create_dir_all(&root).expect("mkdir");
        marker(&root);
        write(
            &root.join("query.yml"),
            r#"
info:
  name: query-url
  type: http
http:
  method: GET
  url: http://example.test/x?a=1&b=2
"#,
        );
        let store = store(&root);
        let report = import_bruno_dir(&root, &store).expect("import");
        assert_eq!(report.imported, 1, "{:?}", report.warnings);
        assert_eq!(
            find(&store.list(), "query-url").url,
            "http://example.test/x?a=1&b=2"
        );
    }
}
