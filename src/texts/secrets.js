// Why a secret could not be had, and how to replace one that a server refused. A text is printed by sayText of
// src/texts/say.js, never written at the call. The forms are those of docs/LANGUAGE.md. The name of a secret stands
// bare. No hole is filled with a value of a secret, the output of a command or the content of a file.
// notSetName of src/secrets/secret-sources.js reads whyNotSet, whyVariableNotSet, whyStoreNotSet and loginKeyAlone,
// also in logs of before: their words stay as they are.

export const SECRET_TEXTS = Object.freeze({
  // A source without a usable value. {what} is the name, or one of the three below it.
  whyNotSet: '{name} is not set',
  whyVariableNotSet: 'env {name} is not set',
  whyStoreNotSet: 'secrets {name} is not set; run {command}',
  whyStoreWhat: 'secrets {name}',
  whyVariableWhat: 'env {name}',
  whyFileWhat: 'the file',
  whyEmpty: '{what} is empty{more}',
  whyHolds: '{what} holds {unusable}{more}',
  whyUnusable: 'more than 64 KiB, a NUL character or text that is not UTF-8',
  whyReplace: '; replace it with {command}',
  whySetCommand: 'ksproxy secrets set {name}',
  whySetFileCommand: 'ksproxy secrets set {name} --from-file PATH',
  whyBashStopped: 'bash: stopped',
  // The question of a source, and what became of a typed value.
  whyAsk: '{label}{name} for {about} (hidden, Enter to skip): ',
  whyRemembered: 'remembered {name}',
  whyNotRemembered: '{name} was not remembered: {why}',

  // The command of a secret.
  commandPrinted: '{name}: the command printed {unusable}',
  commandNotStarted: '{name}: the command failed (it could not start)',
  commandTimedOut: '{name}: the command timed out after {n} {n|second|seconds}',
  commandSignal: '{name}: the command failed (signal {signal})',
  commandExit: '{name}: the command failed (exit code {code})',
  commandCutOff: '{name}: the command failed (its output was not closed)',
  commandNothing: '{name}: the command printed nothing',

  // The private files.
  privateStopping: '{name}: not written, since ksproxy is stopping',
  privateSshFolder: '{name}: the path of the folder for private files holds % or ${open}, which ssh reads as special; set KSPROXY_STATE_DIR to another folder',
  privateFolder: '{name}: the folder for private files is not a folder of this user',
  privateNotWritten: '{name}: could not write the private file ({code})',
  privateOvertaken: '{name}: not written, since it was stopped, removed or written again meanwhile',
  privateNotLookedUp: '{name} was not looked up for this connection',

  // A kubeconfig that was not taken. {field} is a place in it.
  kubeRelative: '{field} is a relative path; use {instead} or an absolute path',
  kubeNoContext: 'it has no current-context',
  kubeContextUnnamed: 'its current-context names no context',
  kubeNoCluster: 'the cluster of its current context is missing',
  kubeNoServer: 'the cluster of its current context has no server',
  kubeNoUser: 'the user of its current context is missing',
  kubeStopped: '{name}: stopped before the kubeconfig was checked',
  kubeNotStarted: '{name}: kubectl could not start, so the kubeconfig was not checked',
  kubeTimedOut: '{name}: kubectl timed out after {n} {n|second|seconds}, so the kubeconfig was not checked',
  kubeUnreadable: '{name}: kubectl cannot read it as a kubeconfig',

  // The files of the store: no text holds a value, a name, a path or a part of the key.
  sealedNot: 'not a sealed file of the store',
  sealedOtherKey: 'the file does not open with the key of the store',
  sealedNotJson: 'the file is not JSON',
  sealedNotEntry: 'the file is not an entry of the store',
  sealedNotRegular: 'the file is not a regular file',
  sealedTooLarge: 'the file is larger than 1 MiB',
  sealedUnreadable: 'the file cannot be read',
  sealedUnknownFile: 'an unknown kind of sealed file',
  sealedBadKey: 'the key of the store is not 32 bytes',
  sealedUnknownType: 'an unknown type of entry',

  // An ssh login with a saved password.
  wayFile: 'the password came from its file in "credentials"; change the file and start again',
  wayBash: 'the password came from its bash source in "credentials"; change what it gives and start again',
  wayVariable: '{name} came from the variable {name}; change it and start again',
  wayCommand: '{name} came from its command in "secrets"; change what the command gives and start again',
  wayStore: 'to replace {name}, run ksproxy secrets set {name}',
  loginKeyAlone: '{error}; the key alone was tried: {missing}',
  loginNotNeeded: '{name} was not needed: ssh logged in without it',
  loginUnfit: '{name} cannot be an ssh password: it has a line end or is longer than 1023 bytes',
});
