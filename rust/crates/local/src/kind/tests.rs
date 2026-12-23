use super::*;

// Root lists every folder, so the folder that `open` cannot list is one that is not there.
#[test]
fn a_folder_that_cannot_be_listed_has_no_secret_files_to_name() {
    let target = json!({"cwd": "/nonexistent-ksp-local"});
    let target = target.as_object().expect("an object");
    assert_eq!(loose_secrets(target), Vec::<String>::new());
}
