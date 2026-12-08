use std::path::Path;
use std::process::Command;

use lopdf::{Document, Object, Stream, dictionary};

fn make_pdf(path: &Path, pages: usize, width: i64) {
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let mut kids = Vec::new();
    for _ in 0..pages {
        let content = doc.add_object(Stream::new(dictionary! {}, b"0 0 m".to_vec()));
        kids.push(Object::Reference(doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content,
        })));
    }
    // MediaBox inherited from the page tree, so the merge must copy it to each page.
    doc.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => pages as i64,
            "MediaBox" => vec![0.into(), 0.into(), width.into(), 72.into()],
        }),
    );
    let catalog = doc.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    doc.trailer.set("Root", catalog);
    doc.save(path).unwrap();
}

fn run(dir: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_pypdfmerge"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn tmp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("pypdfmerge-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn merges_page_counts_in_order() {
    let dir = tmp("order");
    make_pdf(&dir.join("a.pdf"), 2, 100);
    make_pdf(&dir.join("b.pdf"), 3, 200);

    let out = run(&dir, &["a.pdf", "b.pdf", "-o", "out.pdf"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let size = std::fs::metadata(dir.join("out.pdf")).unwrap().len();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        format!("out.pdf (5 pages, {size} bytes)")
    );

    let merged = Document::load(dir.join("out.pdf")).unwrap();
    let widths: Vec<i64> = merged
        .get_pages()
        .values()
        .map(|id| {
            let page = merged.get_dictionary(*id).unwrap();
            page.get(b"MediaBox").unwrap().as_array().unwrap()[2]
                .as_i64()
                .unwrap()
        })
        .collect();
    assert_eq!(widths, [100, 100, 200, 200, 200]);
}

#[test]
fn default_output_is_merged_pdf() {
    let dir = tmp("default");
    make_pdf(&dir.join("a.pdf"), 1, 100);

    let out = run(&dir, &["a.pdf", "a.pdf"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).starts_with("merged.pdf (2 pages, "));
    assert_eq!(
        Document::load(dir.join("merged.pdf"))
            .unwrap()
            .get_pages()
            .len(),
        2
    );
}

#[test]
fn missing_inputs_fail() {
    let dir = tmp("missing");
    make_pdf(&dir.join("a.pdf"), 1, 100);

    let out = run(&dir, &["a.pdf", "x.pdf", "y.pdf"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stderr).trim(),
        "error: not found: x.pdf, y.pdf"
    );
    assert!(!dir.join("merged.pdf").exists());
}

#[test]
fn no_arguments_is_usage_error() {
    let out = run(&std::env::temp_dir(), &[]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn invalid_pdf_fails() {
    let dir = tmp("invalid");
    std::fs::write(dir.join("bad.pdf"), "not a pdf").unwrap();

    let out = run(&dir, &["bad.pdf"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("cannot read bad.pdf"));
}
