//! The kind `local`: commands on this computer, in a folder of the owner (src/kinds/local/index.js and scope.js; what
//! folder.js does is `ksp_base::local_folder`).

mod kind;
pub mod scope;

pub use kind::LocalKind;
