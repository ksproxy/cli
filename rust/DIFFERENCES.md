# Where the Rust program differs from the Node version

One entry for each difference that cannot be removed, with an example. The owner decides.

## Half of a surrogate pair

JavaScript text can hold half of a pair (`"\ud800"`); Rust text cannot, and `serde_json` refuses the whole line.

- Input that holds one is refused as not valid. Example: the request `{"command":"echo \ud800"}` is not valid JSON for ksproxy.
- Where ksproxy itself cuts a pair in two, the half is U+FFFD, which Node also writes to a file or a terminal. Example: `clip("a😀b", 3)` is `a�…`.
