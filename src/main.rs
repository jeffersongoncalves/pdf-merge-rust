use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, anyhow};
use clap::Parser;
use lopdf::{Dictionary, Document, Object, ObjectId};

/// Merge multiple PDF files into one.
#[derive(Parser)]
#[command(name = "pypdfmerge", version)]
struct Cli {
    /// PDF files to merge, in order
    #[arg(required = true)]
    pdfs: Vec<PathBuf>,

    /// Output PDF path (default: merged.pdf)
    #[arg(short, long, default_value = "merged.pdf", hide_default_value = true)]
    output: PathBuf,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let missing: Vec<String> = cli
        .pdfs
        .iter()
        .filter(|p| !p.exists())
        .map(|p| p.display().to_string())
        .collect();
    if !missing.is_empty() {
        eprintln!("error: not found: {}", missing.join(", "));
        return ExitCode::FAILURE;
    }

    match merge(&cli.pdfs, &cli.output) {
        Ok(pages) => {
            let size = std::fs::metadata(&cli.output).map(|m| m.len()).unwrap_or(0);
            println!("{} ({pages} pages, {size} bytes)", cli.output.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// Merges `pdfs` in order into `output` and returns the page count.
fn merge(pdfs: &[PathBuf], output: &Path) -> Result<usize> {
    let docs = pdfs
        .iter()
        .map(|p| Document::load(p).with_context(|| format!("cannot read {}", p.display())))
        .collect::<Result<Vec<_>>>()?;
    let mut merged = merge_documents(docs)?;
    let pages = merged.get_pages().len();
    merged
        .save(output)
        .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(pages)
}

// Adapted from lopdf's examples/merge.rs (MIT). ponytail: source outlines/bookmarks
// are dropped (pypdf keeps them); add outline merging if anyone asks.
fn merge_documents(docs: Vec<Document>) -> Result<Document> {
    let mut max_id = 1;
    let mut pages = BTreeMap::new();
    let mut objects = BTreeMap::new();

    for mut doc in docs {
        // Copy inherited attributes onto each page before the page tree is rebuilt.
        for page_id in doc.get_pages().into_values() {
            let page = materialize_page(&doc, page_id)?;
            doc.objects.insert(page_id, Object::Dictionary(page));
        }
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        for id in doc.get_pages().into_values() {
            pages.insert(id, doc.get_object(id)?.to_owned());
        }
        objects.extend(doc.objects);
    }

    let mut out = Document::with_version("1.5");
    let mut catalog: Option<(ObjectId, Object)> = None;
    let mut pages_root: Option<ObjectId> = None;

    for (id, object) in objects {
        match object.type_name().unwrap_or(b"") {
            b"Catalog" => {
                if catalog.is_none() {
                    catalog = Some((id, object));
                }
            }
            b"Pages" => {
                if pages_root.is_none() {
                    pages_root = Some(id);
                }
            }
            b"Page" | b"Outlines" | b"Outline" => {}
            _ => {
                out.objects.insert(id, object);
            }
        }
    }

    let pages_id = pages_root.ok_or_else(|| anyhow!("pages root not found"))?;
    let (catalog_id, catalog) = catalog.ok_or_else(|| anyhow!("catalog not found"))?;

    let count = pages.len() as u32;
    let mut kids = Vec::with_capacity(pages.len());
    for (id, page) in pages {
        let mut dict = page.as_dict()?.clone();
        dict.set("Parent", pages_id);
        out.objects.insert(id, Object::Dictionary(dict));
        kids.push(Object::Reference(id));
    }

    let mut root = Dictionary::new();
    root.set("Type", "Pages");
    root.set("Count", count);
    root.set("Kids", kids);
    out.objects.insert(pages_id, Object::Dictionary(root));

    let mut catalog = catalog.as_dict()?.clone();
    catalog.set("Pages", pages_id);
    catalog.remove(b"Outlines");
    out.objects.insert(catalog_id, Object::Dictionary(catalog));

    out.trailer.set("Root", catalog_id);
    out.max_id = out.objects.keys().map(|(n, _)| *n).max().unwrap_or(0);
    out.renumber_objects();
    Ok(out)
}

fn inherited(doc: &Document, page_id: ObjectId, key: &[u8]) -> Result<Option<Object>> {
    let mut current = page_id;
    let mut seen = HashSet::new();
    loop {
        if !seen.insert(current) {
            return Err(anyhow!("page tree has a reference cycle"));
        }
        let node = doc.get_dictionary(current)?;
        if let Ok(value) = node.get(key)
            && let Ok((_, resolved)) = doc.dereference(value)
            && !matches!(resolved, Object::Null)
        {
            return Ok(Some(value.clone()));
        }
        match node.get(b"Parent") {
            Ok(Object::Reference(parent)) => current = *parent,
            _ => return Ok(None),
        }
    }
}

fn materialize_page(doc: &Document, page_id: ObjectId) -> Result<Dictionary> {
    let mut page = doc.get_dictionary(page_id)?.clone();
    // ponytail: US Letter fallback for a page with no MediaBox, like most readers.
    let media_box = inherited(doc, page_id, b"MediaBox")?
        .unwrap_or_else(|| vec![0.into(), 0.into(), 612.into(), 792.into()].into());
    if let Some(crop_box) = inherited(doc, page_id, b"CropBox")? {
        page.set("CropBox", crop_box);
    }
    let resources =
        inherited(doc, page_id, b"Resources")?.unwrap_or_else(|| Dictionary::new().into());
    if let Some(rotate) = inherited(doc, page_id, b"Rotate")? {
        page.set("Rotate", rotate);
    }
    page.set("MediaBox", media_box);
    page.set("Resources", resources);
    Ok(page)
}
