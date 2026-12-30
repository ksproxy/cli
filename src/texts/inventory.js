// The errors of an inventory file as a whole: it cannot be read, its JSON or its shape is wrong, others can change it, it
// takes a port of another project, or a CA file it names cannot be used; and the frame of a kind of its own. A text is
// printed by sayText of src/texts/say.js, never written at the call. The forms are those of docs/LANGUAGE.md. {where} of
// a refusal of one entry stands first: src/secrets/credentials.js cuts it off by that place.

// The commands that fix who can change a file: the owner copies them, so they are never reworded.
export const INVENTORY_FIXED = Object.freeze({
  chownFix: 'sudo chown $(id -un) {path}',
  chmodFix: '{sudo}chmod {who}-w {path}',
});

export const INVENTORY_TEXTS = Object.freeze({
  // The file and its JSON.
  // The path of a socket of this machine, which the system limits.
  invSocketTooLong: 'the socket path is too long ({bytes} bytes, limit {limit}): "{path}"; set KSPROXY_STATE_DIR to a shorter folder',
  invSocketTooLongProject: 'the socket path is too long ({bytes} bytes, limit {limit}): "{path}"; set KSPROXY_STATE_DIR to a shorter folder or use a shorter project name',
  invNotFound: 'inventory not found: "{file}"; run {command} to write one',
  invNotRead: 'could not read inventory "{file}": {why}',
  invNotJson: 'inventory "{file}" is not valid JSON{where}{hint}',
  invAtLine: ' at line {line}, column {column}',
  invBackslash: '; in the inventory file a backslash is written twice: \\\\*',
  invFileProblem: 'inventory "{file}": {problem}',
  invWrittenTwice: '"{key}" is written twice{where}, again at line {line}, column {column}; {action}',
  invInParent: ' in "{parent}"',
  invKeepOne: 'keep one',
  invPutBoth: 'put both into one',
  invNotRegular: 'is not a regular file',
  invTooLarge: 'is larger than {size}',
  // The shape of the file.
  invTopLevel: 'inventory: top level must be an object',
  invMustObject: '{where}: must be an object',
  invMustArray: '{where}: must be an array',
  invUnknownField: '{where}: unknown field "{key}"',
  invTopBothOne: '{keys} is at the top level and in "targets"; put its entries into the list in "targets"',
  invTopBothMany: '{keys} are at the top level and in "targets"; put their entries into the lists in "targets"',
  invTopMoveOne: '{keys} is at the top level, but this file has "targets"; move it into "targets"',
  invTopMoveMany: '{keys} are at the top level, but this file has "targets"; move them into "targets"',
  invForwardsInTargets: 'inventory: "{key}" is in "targets", but the port forwards are a section of their own, beside "targets"; move it to the top level',
  invSettingInTargets: 'inventory: "{key}" is in "targets", but it is a field of the whole file; move it to the top level',
  invForwardsShape: 'inventory: {section}: must be an object with the lists {lists}',
  invCaList: 'inventory: extraCaFiles: must be a list of paths',
  invCaNone: 'inventory: extraCaFiles: must name at least one file',
  invCaSame: '{where}: names the same file as extraCaFiles[{first}]',
  // The frame of a kind of the file's own; {quoted} is its name as a JSON string, {where} its plain name.
  invKindReserved: '{quoted} is a word that ksproxy uses itself; choose another name',
  invKindOfKsproxy: '{quoted} is a kind of ksproxy itself; choose another name',
  invKindName: '{quoted}: name: must be 2 to 16 lower-case letters and digits, starting with a letter',
  invKindLabel: '{quoted}: label: must be 1 to 4 lower-case letters, digits and "-", starting with a letter',
  invKindLabelTaken: '{quoted}: label: "{label}" is the label of a kind of ksproxy itself; write another "label"',
  invKindDescription: '{where}: description: must be a string',
  // Other projects.
  invDefaultInventory: 'the default inventory',
  invProject: 'project "{name}"',
  invFolderNotRead: 'could not read the folder "{folder}": {why}',
  invProtect: 'could not read "{file}" to protect the files it names{why}',
  invPortUsed: 'port {port} is also used by {where}; give each project its own port',
  invCheckPorts: 'could not read "{file}" to check its ports{why}',
  // Who can change the files.
  invOwnedBy: 'owned by user {uid}, not by you or root',
  invWritableGroup: 'writable by its group',
  invWritableOthers: 'writable by others',
  invWritableBoth: 'writable by its group and others',
  invNotChecked: 'could not be checked: {code}',
  invNamesFile: 'the inventory names a file in it that is not there yet; name a file in a folder that only you can write',
  invCanBeChanged: '{what} can be changed by other users, so it is not used',
  invWhole: 'the inventory',
  invFix: '{what}; fix: {commands}',
  invWriteRoot: 'could not write "{file}": "{folder}" is owned by root and you cannot write there, so it needs sudo to change (not sudo ksproxy: its home folder would be the one of root); see Inventory permissions in the README',
  invWriteRefused: 'could not write "{file}": no permission to write in "{folder}" ({code})',
  // The extra CA files.
  invCaFile: 'extra CA file "{file}": {why}',
  invCaUnread: 'could not be read',
  invCaNoCertificate: 'extra CA file "{file}": holds no certificate',
  invCaBadCertificate: 'extra CA file "{file}": holds a certificate that could not be read',
  invCaNode: 'extra CA files need Node 24.5 or later',
  invCaTwice: 'extra CAs were already set',
  invCertificate: 'certificate {digits}',
  invCaLine: 'extra CA: {name}, until {date} (from "{file}")',
  invCaExpired: '{line}, expired',
  invCaSoon: '{line}, expires within 30 days',
  invSystemCas: 'the system\'s CAs could not be read for the bundle of psql, mysql and sqlcmd: {why}',
});
