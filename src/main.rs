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

// Adapted from lopdf's examples/merge.rs (MIT). Outlines: like pypdf's
// PdfWriter.append, each input's top-level bookmarks are appended in order under one
// root. Renumbering keeps page references valid, so explicit destinations need no
// remapping. ponytail: named destinations (/Names /Dests) survive only for the first
// input, whose catalog is kept; copy the name trees if anyone needs the rest.
fn merge_documents(docs: Vec<Document>) -> Result<Document> {
    let mut max_id = 1;
    let mut pages = BTreeMap::new();
    let mut objects = BTreeMap::new();
    let mut outline_tops = Vec::new();

    for mut doc in docs {
        // Copy inherited attributes onto each page before the page tree is rebuilt.
        for page_id in doc.get_pages().into_values() {
            let page = materialize_page(&doc, page_id)?;
            doc.objects.insert(page_id, Object::Dictionary(page));
        }
        doc.renumber_objects_with(max_id);
        max_id = doc.max_id + 1;
        outline_tops.extend(top_outline_items(&doc));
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
            b"Page" | b"Outlines" => {}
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

    out.max_id = out.objects.keys().map(|(n, _)| *n).max().unwrap_or(0);

    let mut catalog = catalog.as_dict()?.clone();
    catalog.set("Pages", pages_id);
    catalog.remove(b"Outlines");
    if !outline_tops.is_empty() {
        catalog.set("Outlines", link_outlines(&mut out, &outline_tops)?);
    }
    out.objects.insert(catalog_id, Object::Dictionary(catalog));

    out.trailer.set("Root", catalog_id);
    out.renumber_objects();
    Ok(out)
}

/// Top-level outline item ids of `doc`, following the /First -> /Next chain.
fn top_outline_items(doc: &Document) -> Vec<ObjectId> {
    let mut items = Vec::new();
    let mut next = doc
        .catalog()
        .and_then(|c| c.get_deref(b"Outlines", doc))
        .and_then(Object::as_dict)
        .and_then(|o| o.get(b"First"))
        .and_then(Object::as_reference)
        .ok();
    while let Some(id) = next {
        if items.contains(&id) {
            break; // malformed cycle
        }
        items.push(id);
        next = doc
            .get_dictionary(id)
            .and_then(|d| d.get(b"Next"))
            .and_then(Object::as_reference)
            .ok();
    }
    items
}

/// Chains `tops` as siblings under a new /Outlines root in `out` and returns its id.
fn link_outlines(out: &mut Document, tops: &[ObjectId]) -> Result<ObjectId> {
    let root_id = out.new_object_id();
    let mut count = 0;
    for (i, id) in tops.iter().enumerate() {
        let item = out.get_dictionary_mut(*id)?;
        item.set("Parent", root_id);
        item.remove(b"Prev");
        item.remove(b"Next");
        if i > 0 {
            item.set("Prev", tops[i - 1]);
        }
        if let Some(next) = tops.get(i + 1) {
            item.set("Next", *next);
        }
        // Root /Count = visible items: each top item plus its open descendants.
        count += 1 + item
            .get(b"Count")
            .and_then(Object::as_i64)
            .unwrap_or(0)
            .max(0);
    }
    let mut root = Dictionary::new();
    root.set("Type", "Outlines");
    root.set("First", tops[0]);
    root.set("Last", tops[tops.len() - 1]);
    root.set("Count", count);
    out.objects.insert(root_id, Object::Dictionary(root));
    Ok(root_id)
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
