//! `pageFiles` of src/web/page-process.js: the fixed files of the page, which are in the program itself.

/// A file that the page serves.
#[derive(Clone, Copy)]
pub(crate) struct PageFile {
    pub name: &'static str,
    pub kind: &'static str,
    pub body: &'static [u8],
}

const HTML: &str = "text/html; charset=utf-8";
const CSS: &str = "text/css; charset=utf-8";
const JS: &str = "text/javascript; charset=utf-8";

// A file of src/web/page, as it is there.
macro_rules! file {
    ($name:literal, $kind:ident) => {
        PageFile {
            name: $name,
            kind: $kind,
            body: include_bytes!(concat!("../../../../src/web/page/", $name)),
        }
    };
}

/// In the order of the folder, then the one file of vendor/ that is served.
pub(crate) fn page_files() -> &'static [PageFile] {
    &[
        file!("agent-text.js", JS),
        file!("app.js", JS),
        file!("charts.js", JS),
        file!("commands.js", JS),
        file!("dom.js", JS),
        file!("dropdown.js", JS),
        file!("icons.js", JS),
        file!("index.html", HTML),
        file!("json-view.js", JS),
        file!("log-table.js", JS),
        file!("marks.js", JS),
        file!("pager.js", JS),
        file!("panels.js", JS),
        file!("pretty.js", JS),
        file!("rule-parts.js", JS),
        file!("run.js", JS),
        file!("store.js", JS),
        file!("style.css", CSS),
        file!("test-parts.js", JS),
        file!("theme-init.js", JS),
        file!("theme.js", JS),
        file!("views.js", JS),
        file!("words.js", JS),
        file!("vendor/pico.min.css", CSS),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksp_base::answers;
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    // The folder of the page as the JavaScript reads it: every file with a known type, and the one file of vendor/.
    fn folder() -> BTreeMap<String, Vec<u8>> {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../src/web/page");
        let mut files = BTreeMap::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if entry.file_type().unwrap().is_file()
                && [".html", ".css", ".js", ".svg"].iter().any(|end| name.ends_with(end))
            {
                files.insert(name, std::fs::read(entry.path()).unwrap());
            }
        }
        files.insert(
            "vendor/pico.min.css".into(),
            std::fs::read(format!("{dir}/vendor/pico.min.css")).unwrap(),
        );
        files
    }

    // test/web-page-process.test.js, test/build-binary.test.js and test/web-page-safety.test.js: the files of the page.
    #[test]
    fn the_program_holds_the_files_of_the_folder_and_nothing_else() {
        let kept: BTreeMap<String, Vec<u8>> = page_files()
            .iter()
            .map(|file| (file.name.to_owned(), file.body.to_vec()))
            .collect();
        let folder = folder();
        assert_eq!(kept.keys().collect::<Vec<_>>(), folder.keys().collect::<Vec<_>>());
        assert_eq!(kept, folder);
        assert_eq!(page_files().len(), kept.len(), "no name twice");
    }

    #[test]
    fn each_file_has_its_type_and_the_style_of_pico_comes_first() {
        let kind = |name: &str| page_files().iter().find(|file| file.name == name).unwrap().kind;
        assert_eq!(kind("index.html"), "text/html; charset=utf-8");
        assert_eq!(kind("style.css"), "text/css; charset=utf-8");
        assert_eq!(kind("vendor/pico.min.css"), "text/css; charset=utf-8");
        assert_eq!(kind("app.js"), "text/javascript; charset=utf-8");
        let index = page_files().iter().find(|file| file.name == "index.html").unwrap().body;
        let index = String::from_utf8_lossy(index);
        assert!(index.contains(
            "<link rel=\"stylesheet\" href=\"vendor/pico.min.css\">\n<link rel=\"stylesheet\" href=\"style.css\">"
        ));
    }

    // The recorded answer is that of the folder as it was; the types are what it holds the list to.
    #[test]
    fn the_types_are_those_of_node() {
        answers::check("web.page-process", "ownPageFiles", |_| {
            let files: ksp_base::Object = page_files()
                .iter()
                .map(|file| {
                    (
                        file.name.to_owned(),
                        json!({"type": file.kind, "body": {"$": "bytes", "v": ksp_base::js::base64_encode(file.body)}}),
                    )
                })
                .collect();
            Ok(Value::Object(files))
        });
    }
}
