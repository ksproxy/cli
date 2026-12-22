# Where the Rust program differs from the Node version

One entry for each difference that cannot be removed, with an example. The owner decides.

## Half of a surrogate pair

JavaScript text can hold half of a pair (`"\ud800"`); Rust text cannot, and `serde_json` refuses the whole line.

- Input that holds one is refused as not valid. Example: the request `{"command":"echo \ud800"}` is not valid JSON for ksproxy. So is a half that a second equal key replaces: `{"a":"\ud800","a":1}`, where Node keeps only the second value.
- Where ksproxy itself cuts a pair in two, the half is U+FFFD, which Node also writes to a file or a terminal. Example: `clip("a😀b", 3)` is `a�…`.

## A server name that is not ASCII, after a reconnect

`ksproxy start` keeps the server of a `uriEnv` target to say when a reconnect uses another one. Node writes a host that is not ASCII in its punycode form first; Rust only lower-cases it (no package for it). So the line `now connects to another server` can appear where Node gives none, when a string changes between the two spellings of one server. Example: `ÄB.example` and `xn--b-zfa.example`. The same holds for a host that holds `/ ? # @ \`, which no database address does.

## A local target without a folder

A target whose `cwd` is missing or empty allows no word: `the argument a.txt points outside this target's folder`. Node takes the folder that ksproxy runs in for an empty `cwd`. The inventory never gives such a target.

## The words for a program that cannot be run with such an argument

An argument or a path that holds the byte 0 cannot be handed to a program. Node and Rust both refuse it and report that the program did not start, with other words. Example: Node `The argument 'args[1]' must be a string without null bytes. Received ...` (which repeats the argument), Rust `spawn /bin/echo nul byte found in provided data`.

## JSON that Node reads and `js::parse` refuses

- A number that no f64 holds. Example: `{"n":1e400}` is `Infinity` to Node; ksproxy in Rust says the text is not valid JSON.
- 128 levels of arrays and objects, or more. Node reads far deeper and then refuses a call of more than 64 levels as too deep; a call of 128 levels or more is refused here as not valid JSON. The limit keeps any input from running ksproxy out of stack.

## The marks of Unicode

`js::is_nonspacing_mark` and `js::is_enclosing_mark` (`\p{Mn}`, `\p{Me}`) and the case of letters were tabled with Node 24.24. A newer Node can know a character that they do not.

## A damaged or strange compressed reply

- A gzip reply whose later member has another method than deflate, or that is one wrong byte alone: Rust says `the reply was cut off`, Node gives the text. Example: the single byte `x` under `content-encoding: gzip`.
- The work of one reply is limited: all layers of its encodings together may make 64 times the output limit and 1 MB. Past that it is `the reply was cut off`. Node has no such limit and can work for seconds on a few thousand bytes that give no text.
## A home folder that is set but empty

With `HOME=` (set, empty) Node takes it, so that `~/.ksproxy` is a folder under the working one. Rust takes the home folder of the user's entry in the system instead.
