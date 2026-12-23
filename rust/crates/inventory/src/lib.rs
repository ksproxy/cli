//! The part `inventory` of ksproxy (plans: rust, section 2): the inventory file, the port forwards, what the files of
//! other projects keep from a command, who may change a file, and the picker.

pub mod doctor_folder;
pub mod inventory;
pub mod inventory_access;
pub mod portforward;
pub mod projects;
pub mod raw_inventory;
pub mod select;
