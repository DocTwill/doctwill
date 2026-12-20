//! A project saved on disk is read through its actual .pbip entry point.
//! Only the allowlisted siblings become part of a deterministic, bounded
//! in-memory ZIP. This gives the cache and all bindings the same input hash.
//! Bytes supplied with a file name never grant access to the filesystem.
use super::*;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub(super) fn model_file(path: &[u8]) -> bool {
    matches!(path, b"model.bim" | b"definition.pbism")
        || (path.starts_with(b"definition/") && path.ends_with(b".tmdl"))
}

pub fn is_model_dir(path: &Path) -> bool {
    if !path
        .extension()
        .is_some_and(|s| s == "SemanticModel" || s == "Dataset")
        || !path.symlink_metadata().is_ok_and(|m| m.is_dir())
    {
        return false;
    }
    if ["model.bim", "definition.pbism"]
        .iter()
        .any(|n| path.join(n).symlink_metadata().is_ok())
    {
        return true;
    }
    let def = path.join("definition");
    if !def.symlink_metadata().is_ok_and(|m| m.is_dir()) {
        return false;
    }
    [def.clone(), def.join("tables")].iter().any(|dir| {
        dir.symlink_metadata().is_ok_and(|m| m.is_dir())
            && fs::read_dir(dir).is_ok_and(|mut files| {
                files.any(|file| {
                    file.is_ok_and(|e| e.path().extension().is_some_and(|s| s == "tmdl"))
                })
            })
    })
}

fn child(path: &str, suffixes: &[&str]) -> Result<String> {
    if path.is_empty()
        || path.starts_with('.')
        || path.contains(['/', '\\', ':', '\0'])
        || !suffixes.iter().any(|s| path.ends_with(s))
        || path.len() > 255
    {
        return Err(invalid("unsafe or unsupported Power BI project path"));
    }
    Ok(path.to_owned())
}

fn report_dir(entry: &Value) -> Result<String> {
    let [artifact] = list(&entry["artifacts"]) else {
        return Err(invalid("expected one Power BI report artifact"));
    };
    child(string(&artifact["report"]["path"]), &[".Report"])
}

fn model_dir(def: &Value) -> Result<Option<String>> {
    let by_path = &def["datasetReference"]["byPath"];
    if by_path.is_null() {
        return Ok(None);
    }
    let path = string(&by_path["path"])
        .strip_prefix("../")
        .ok_or_else(|| invalid("expected a sibling Power BI model"))?;
    child(path, &[".SemanticModel", ".Dataset"]).map(Some)
}

fn checked(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(invalid("linked Power BI project member"));
        }
    }
    if m.is_symlink() || !(m.is_file() || m.is_dir()) {
        return Err(invalid("linked or irregular Power BI project member"));
    }
    Ok(m)
}

struct Folder {
    root: PathBuf,
    limits: Limits,
    entries: usize,
    bytes: usize,
    zip: ZipWriter<Cursor<Vec<u8>>>,
}

impl Folder {
    fn count(&mut self) -> Result<()> {
        self.entries += 1;
        let max = office::package_limit(&self.limits);
        if self.entries > max {
            return Err(Error::Limit("max_entries", max));
        }
        Ok(())
    }

    fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        self.bytes = self.bytes.saturating_add(data.len());
        if self.bytes > self.limits.max_archive_bytes {
            return Err(Error::Limit(
                "max_archive_bytes",
                self.limits.max_archive_bytes,
            ));
        }
        self.zip
            .start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .map_err(invalid)?;
        self.zip.write_all(data)?;
        Ok(())
    }

    fn file(&mut self, name: &str) -> Result<Vec<u8>> {
        let path = self.root.join(name);
        let meta = checked(&path)?;
        if !meta.is_file() || !path.canonicalize()?.starts_with(&self.root) {
            return Err(invalid("expected a local Power BI definition file"));
        }
        let mut opts = fs::OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        }
        let available = self.limits.max_input_bytes.saturating_sub(self.bytes);
        if meta.len() > available as u64 {
            return Err(Error::Limit("max_input_bytes", self.limits.max_input_bytes));
        }
        let mut data = Vec::new();
        opts.open(path)?
            .take((available as u64).saturating_add(1))
            .read_to_end(&mut data)?;
        if data.len() > available {
            return Err(Error::Limit("max_input_bytes", self.limits.max_input_bytes));
        }
        self.add(name, &data)?;
        Ok(data)
    }

    // Visit only known branches. In particular, leave editor caches,
    // roles, static resources and unrelated files alone.
    fn collect(&mut self, base: &str, parts: &[&str], model: bool) -> Result<()> {
        doctwill_core::cancel::check()?;
        let dir = if parts.is_empty() {
            base.to_owned()
        } else {
            format!("{base}/{}", parts.join("/"))
        };
        let path = self.root.join(&dir);
        if !checked(&path)?.is_dir() || !path.canonicalize()?.starts_with(&self.root) {
            return Err(invalid("expected a local Power BI project directory"));
        }
        let mut names = Vec::new();
        for e in fs::read_dir(path)? {
            self.count()?;
            names.push(
                e?.file_name()
                    .into_string()
                    .map_err(|_| invalid("invalid Power BI project name"))?,
            );
        }
        names.sort_unstable();
        for leaf in &names {
            let mut nodes = parts.to_vec();
            nodes.push(leaf);
            let (folder, file) = if model {
                (
                    matches!(nodes.as_slice(), ["definition"] | ["definition", "tables"]),
                    matches!(
                        nodes.as_slice(),
                        ["model.bim" | "definition.pbism"]
                            | [
                                "definition",
                                "model.tmdl"
                                    | "relationships.tmdl"
                                    | "expressions.tmdl"
                                    | "database.tmdl"
                            ]
                    ) || matches!(nodes.as_slice(),["definition","tables",n] if n.ends_with(".tmdl")),
                )
            } else {
                (
                    matches!(
                        nodes.as_slice(),
                        ["definition"]
                            | ["definition", "pages"]
                            | ["definition", "pages", _]
                            | ["definition", "pages", _, "visuals"]
                            | ["definition", "pages", _, "visuals", _]
                    ),
                    matches!(
                        nodes.as_slice(),
                        ["report.json"]
                            | ["definition", "report.json"]
                            | ["definition", "pages", "pages.json"]
                            | ["definition", "pages", _, "page.json"]
                            | ["definition", "pages", _, "visuals", _, "visual.json"]
                    ),
                )
            };
            if file {
                self.file(&format!("{dir}/{leaf}"))?;
            } else if folder {
                self.collect(base, &nodes, model)?;
            }
        }
        Ok(())
    }
}

/// Used only at real path boundaries, before constructing buffered input.
pub fn project_input(path: &Path, data: Vec<u8>, limits: Limits) -> Result<Vec<u8>> {
    let direct = path.file_name().is_some_and(|f| f == "definition.pbir");
    if !(direct
        || path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pbip")))
        || data.starts_with(b"PK")
    {
        return Ok(data);
    }
    if !checked(path)?.is_file() {
        return Err(invalid("expected a Power BI project file"));
    }
    let entry = json(&decode(&data)?)?;
    let mut root = path.canonicalize()?;
    root.pop();
    let report = if direct {
        let Some(name) = root
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| n.ends_with(".Report"))
        else {
            return Ok(data);
        };
        checked(
            path.parent()
                .ok_or_else(|| invalid("missing Power BI report directory"))?,
        )?;
        let report = child(name, &[".Report"])?;
        root.pop();
        report
    } else {
        report_dir(&entry)?
    };
    let mut folder = Folder {
        root,
        limits,
        entries: 0,
        bytes: 0,
        zip: ZipWriter::new(Cursor::new(Vec::new())),
    };
    folder.count()?;
    let model = if direct {
        folder.add(&format!("{report}/definition.pbir"), &data)?;
        model_dir(&entry)
    } else {
        folder.add("project.pbip", &data)?;
        // Check the report directory itself before opening its descriptor.
        checked(&folder.root.join(&report))?;
        let def = folder.file(&format!("{report}/definition.pbir"))?;
        model_dir(&json(&decode(&def)?)?)
    };
    folder.collect(&report, &[], false)?;
    // The snapshot keeps the original descriptor so read() can warn.
    if let Ok(Some(model)) = model {
        // A report is often shared without its sibling semantic model.
        // Only an absent folder is optional. Never follow a dangling link.
        match fs::symlink_metadata(folder.root.join(&model)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
            Ok(_) => folder.collect(&model, &[], true)?,
        }
    }
    let data = folder.zip.finish().map_err(invalid)?.into_inner();
    if data.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    Ok(data)
}

pub(super) fn read(out: &mut Builder, package: &mut Package<'_>, markers: bool) -> Result<()> {
    let report = if out.doc.metadata.format == Format::Pbir {
        let mut folders = package
            .names
            .keys()
            .filter_map(|p| p.strip_suffix("/definition.pbir"));
        let dir = folders
            .next()
            .ok_or_else(|| invalid("missing Power BI report folder"))?;
        if folders.next().is_some() {
            return Err(invalid("ambiguous Power BI report folder"));
        }
        child(dir, &[".Report"])?
    } else {
        let mut names = package
            .names
            .keys()
            .filter(|n| n.ends_with(".pbip") && !n.contains('/'));
        let entry = names
            .next()
            .ok_or_else(|| invalid("missing Power BI project file"))?
            .to_owned();
        if names.next().is_some() {
            return Err(invalid("ambiguous Power BI project"));
        }
        report_dir(&package.json(&entry)?)?
    };
    let def = package.json(&format!("{report}/definition.pbir"))?;
    record_label(out, &def);
    let legacy = format!("{report}/report.json");
    let prefix = format!("{report}/definition/pages/");
    if package.has(&format!("{prefix}pages.json")) {
        let name = format!("{report}/definition/report.json");
        if package.has(&name) {
            record_label(out, &package.json(&name)?);
        }
        report::split(out, package, &prefix, markers)?;
    } else {
        report::legacy(out, package, &legacy, markers)?;
    }
    match model_dir(&def) {
        Ok(Some(dir)) => read_model(out, package, &dir)?,
        Ok(None) => {
            model::connections(out, &def["datasetReference"]["byConnection"])?;
            incomplete(
                out,
                "The project has no local semantic model. External connections were left closed.",
            );
        }
        Err(_) => incomplete(
            out,
            "The semantic model path is not a supported sibling folder. The path was not followed.",
        ),
    }
    Ok(())
}

pub(super) fn read_model(out: &mut Builder, package: &mut Package<'_>, dir: &str) -> Result<()> {
    let bim = format!("{dir}/model.bim");
    let meta = format!("{dir}/definition.pbism");
    if package.has(&meta) {
        record_label(out, &package.json(&meta)?);
    }
    if package.has(&bim) {
        model::read(out, &package.json(&bim)?)?;
    } else {
        let prefix = format!("{dir}/definition/");
        let files: Vec<_> = package
            .names
            .keys()
            .filter(|n| {
                n.strip_prefix(&prefix).is_some_and(|s| {
                    matches!(
                        s,
                        "model.tmdl" | "relationships.tmdl" | "expressions.tmdl" | "database.tmdl"
                    ) || s
                        .strip_prefix("tables/")
                        .is_some_and(|f| f.ends_with(".tmdl") && !f.contains('/'))
                })
            })
            .cloned()
            .collect();
        if files.is_empty() {
            incomplete(out, "The project's local semantic model was missing.");
            return Ok(());
        }
        let mut tmdl = tmdl::Model::default();
        for name in files {
            tmdl.add(&package.text(&name)?)?;
        }
        tmdl.render(out)?;
    }

    Ok(())
}

/// Return the actual project or model sibling referred to by an entry.
/// Only use local, regular descriptor files and safe single-component names.
pub fn referenced_sibling(path: &Path, limits: Limits) -> Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| invalid("missing project directory"))?;
    let entry = if path.is_dir() {
        path.join("definition.pbir")
    } else {
        path.to_owned()
    };
    if !checked(&entry)?.is_file() {
        return Err(invalid("invalid project descriptor"));
    }
    let mut bytes = Vec::new();
    fs::File::open(entry)?
        .take((limits.max_input_bytes as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    let value = json(&decode(&bytes)?)?;
    let name = if path.is_dir() {
        model_dir(&value)?.ok_or_else(|| invalid("no local model"))?
    } else {
        report_dir(&value)?
    };
    Ok(parent.join(name))
}

pub fn standalone_model(path: &Path, limits: Limits) -> Result<Vec<u8>> {
    if !checked(path)?.is_dir() {
        return Err(invalid("missing Power BI model directory"));
    }
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("invalid Power BI model directory"))?;
    let dir = child(base, &[".SemanticModel", ".Dataset"])?;
    let mut root = path.canonicalize()?;
    root.pop();
    let mut folder = Folder {
        root,
        limits,
        entries: 0,
        bytes: 0,
        zip: ZipWriter::new(Cursor::new(Vec::new())),
    };
    folder.collect(&dir, &[], true)?;
    if folder.bytes == 0 {
        return Err(invalid("missing Power BI model definitions"));
    }
    let data = folder.zip.finish().map_err(invalid)?.into_inner();
    if data.len() > limits.max_input_bytes {
        return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
    }
    Ok(data)
}

/// Project roots within an archive. Keep the member indices, never unpack
/// to disk or resolve references relative to the caller's filesystem.
#[doc(hidden)]
#[derive(Default)]
pub struct ArchiveProjects {
    groups: BTreeMap<usize, (String, Vec<usize>)>,
    failed: BTreeMap<usize, Error>,
    internal: std::collections::HashSet<usize>,
    model_names: BTreeMap<usize, String>,
}

impl ArchiveProjects {
    pub fn scan<R: Read + std::io::Seek>(zip: &mut ZipArchive<R>, limits: Limits) -> Result<Self> {
        let mut result = Self::default();
        if !zip.file_names().flatten().any(|name| {
            name.ends_with(".Report/definition.pbir")
                || name.contains(".SemanticModel/")
                || name.contains(".Dataset/")
        }) {
            return Ok(result);
        }
        let mut names = BTreeMap::new();
        let mut entries = Vec::new();
        let mut reports = Vec::new();
        let mut models = BTreeMap::<String, Vec<usize>>::new();
        let mut definitions = std::collections::HashSet::new();
        let mut remaining = limits.max_archive_bytes as u64;
        for i in 0..zip.len() {
            let f = zip.by_index_data(i).map_err(invalid)?;
            let Ok(name) = std::str::from_utf8(f.name_raw()) else {
                continue;
            };
            if name.ends_with('/') {
                continue;
            }
            remaining = remaining
                .checked_sub(f.size())
                .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
            if name
                .split('/')
                .any(|s| matches!(s, "" | "." | "..") || s.contains(['\\', ':', '\0']))
            {
                continue;
            }
            if name.ends_with(".pbip") {
                entries.push((name.to_owned(), i));
            }
            if name.ends_with(".Report/definition.pbir") {
                reports.push((name.to_owned(), i));
            }
            if let Some((at, _)) = name.match_indices('/').find(|(at, _)| {
                name[..*at].ends_with(".SemanticModel") || name[..*at].ends_with(".Dataset")
            }) {
                if model_file(&name.as_bytes()[at + 1..]) {
                    definitions.insert(name[..at].to_owned());
                }
                models.entry(name[..at].to_owned()).or_default().push(i);
            }
            if names.insert(name.to_owned(), i).is_some() {
                return Err(invalid("duplicate Power BI archive member"));
            }
        }
        let mut claimed = std::collections::HashSet::new();
        let mut projects = Vec::new();
        for (name, i) in entries {
            let base = name.rfind('/').map_or("", |k| &name[..=k]);
            let entry = match Self::descriptor(zip, i, limits) {
                Ok(entry) => entry,
                Err(e) => {
                    result.failed.insert(i, e);
                    continue;
                }
            };
            let report = match report_dir(&entry) {
                Ok(report) => report,
                Err(e) => {
                    result.failed.insert(i, e);
                    // Even an unsupported multi-report project owns its
                    // report folders. Never walk their parts as documents.
                    for artifact in list(&entry["artifacts"]) {
                        if let Ok(dir) = child(string(&artifact["report"]["path"]), &[".Report"])
                            && let Some(&index) = names.get(&format!("{base}{dir}/definition.pbir"))
                            && claimed.insert(index)
                        {
                            projects.push((i, base.to_owned(), dir, index));
                        }
                    }
                    continue;
                }
            };
            let path = format!("{base}{report}/definition.pbir");
            if let Some(&index) = names.get(&path) {
                claimed.insert(index);
                projects.push((i, base.to_owned(), report, index));
            } else {
                result
                    .failed
                    .insert(i, invalid("missing Power BI report descriptor"));
            }
        }
        for (name, i) in reports {
            if claimed.contains(&i) {
                continue;
            }
            let root = name
                .strip_suffix("/definition.pbir")
                .ok_or_else(|| invalid("missing Power BI report root"))?;
            let base = root.rfind('/').map_or("", |k| &root[..=k]);
            projects.push((i, base.to_owned(), root[base.len()..].to_owned(), i));
        }
        let mut budget = limits.max_archive_bytes as u64;
        let mut member_budget = limits.max_entries;
        for (i, base, report, index) in projects {
            let model = match Self::descriptor(zip, index, limits) {
                // Keep the original descriptor. read() warns and retains
                // pages when the model is outside the sibling folder.
                Ok(def) => model_dir(&def).ok().flatten(),
                Err(e) => {
                    result.failed.entry(i).or_insert(e);
                    None
                }
            };
            let mut members = Vec::new();
            if i != index {
                members.push(i);
            }
            for dir in std::iter::once(report)
                .chain(model.filter(|s| definitions.contains(&format!("{base}{s}"))))
            {
                models.remove(&format!("{base}{dir}"));
                let prefix = format!("{base}{dir}/");
                for (_, id) in names
                    .range(prefix.clone()..)
                    .take_while(|(p, _)| p.starts_with(&prefix))
                {
                    member_budget = member_budget
                        .checked_sub(1)
                        .ok_or(Error::Limit("max_entries", limits.max_entries))?;
                    let size = zip.by_index_data(*id).map_err(invalid)?.size();
                    budget = budget
                        .checked_sub(size)
                        .ok_or(Error::Limit("max_archive_bytes", limits.max_archive_bytes))?;
                    result.internal.insert(*id);
                    members.push(*id);
                }
            }
            if !result.failed.contains_key(&i) {
                result.groups.insert(i, (base, members));
            }
        }
        for (root, indices) in models {
            if !definitions.contains(&root) {
                continue;
            }
            let base = root.rfind('/').map_or("", |at| &root[..=at]);
            let first = indices[0];
            result.model_names.insert(first, root.clone());
            result.internal.extend(indices.iter().copied());
            result.groups.insert(first, (base.to_owned(), indices));
        }
        Ok(result)
    }

    fn descriptor<R: Read + std::io::Seek>(
        zip: &mut ZipArchive<R>,
        i: usize,
        limits: Limits,
    ) -> Result<Value> {
        let part = zip.by_index(i).map_err(invalid)?;
        if part.is_symlink() || !part.is_file() {
            return Err(invalid("linked Power BI definition"));
        }
        let bytes = tree::check(&part)?;
        if bytes > limits.max_input_bytes as u64 {
            return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
        }
        let mut data = Vec::new();
        part.take(bytes + 1).read_to_end(&mut data)?;
        if data.len() as u64 != bytes {
            return Err(invalid("invalid Power BI definition size"));
        }
        json(&decode(&data)?)
    }

    pub fn model_name(&self, i: usize) -> Option<&str> {
        self.model_names.get(&i).map(String::as_str)
    }

    pub fn internal(&self, i: usize) -> bool {
        self.internal.contains(&i) && !self.groups.contains_key(&i) && !self.failed.contains_key(&i)
    }

    pub fn package<R: Read + std::io::Seek>(
        &mut self,
        zip: &mut ZipArchive<R>,
        i: usize,
        limits: Limits,
    ) -> Option<Result<Vec<u8>>> {
        if let Some(e) = self.failed.remove(&i) {
            return Some(Err(e));
        }
        let (base, indices) = self.groups.get(&i)?;
        Some(Self::snapshot(zip, base, indices, limits))
    }

    fn snapshot<R: Read + std::io::Seek>(
        zip: &mut ZipArchive<R>,
        base: &str,
        indices: &[usize],
        limits: Limits,
    ) -> Result<Vec<u8>> {
        let mut output = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        let mut left = limits.max_input_bytes as u64;
        for &i in indices {
            doctwill_core::cancel::check()?;
            let part = zip.by_index(i).map_err(invalid)?;
            if !part.is_file() || part.is_symlink() {
                return Err(invalid("linked Power BI project member"));
            }
            let name = std::str::from_utf8(part.name_raw())
                .map_err(invalid)?
                .strip_prefix(base)
                .ok_or_else(|| invalid("unexpected Power BI archive member"))?;
            let size = part.size();
            left = left
                .checked_sub(size)
                .ok_or(Error::Limit("max_input_bytes", limits.max_input_bytes))?;
            output.start_file(name, options).map_err(invalid)?;
            if std::io::copy(&mut part.take(size + 1), &mut output)? != size {
                return Err(invalid("Power BI member size mismatch"));
            }
        }
        let data = output.finish().map_err(invalid)?.into_inner();
        if data.len() > limits.max_input_bytes {
            return Err(Error::Limit("max_input_bytes", limits.max_input_bytes));
        }
        Ok(data)
    }
}
