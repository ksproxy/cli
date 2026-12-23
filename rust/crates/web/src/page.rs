//! src/web/main.js and page-process.js: the page process itself.

use ksp_base::Env;
use ksp_base::traits::Kinds;

/// `runPage`: what the program does in place of its command line when `KSPROXY_PART` says `page`; the exit code.
///
/// It is not async: it listens, then locks the process ("The lock of the page" in rust/INTERFACES.md), and only then
/// makes its own runtime of one thread and reads. Landlock binds the calling thread and those it starts, so **no thread and no runtime may exist
/// when it is called.**
pub fn run_page(env: Env, kinds: Kinds) -> i32 {
    todo!()
}
