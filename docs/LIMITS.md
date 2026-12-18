# Limits of a call

What one call can do, how long it may take and how much of its output you get.

**Contents**

- [One call, one answer](#one-call-one-answer)
- [Output](#output)
- [Time](#time)

## One call, one answer

- No interactive shell, no open connection between calls, no streaming, no file transfer.
- **One exception:** kubectl `create configmap --from-file` sends files of a `fileRoots` folder to the cluster ([kubernetes](kinds/kubernetes.md#the-kubernetes-command-gate)).
- **A large file:** let the server filter or count, and bring back only the result ([ssh examples](kinds/ssh.md#examples), under "Another example").

## Output

Output is cut at 256 KiB per stream, and the answer says so near its top, where a client that shortens long answers still shows it.

| Kind | What the answer shows |
|---|---|
| ssh, Kubernetes, local | A line says how much is shown, and the answer also shows the last 16 KiB. The sizes are close, not exact. |
| every other kind | The first 256 KiB (a little less when paths were removed from it), with `[stdout cut at 256 KiB: the rest was left out]` and no end part. |

- **A call that did not end on its own** (a time limit, a broken reply) loses its last 1 KiB at least, back to the end of a line. So a short output of a call that timed out is not shown: make such a call end on its own.
- **A hint of the kind** says how to narrow the call (`tail -n 200`, a `LIMIT`, the API's paging).
- **`maxOutputKiB`** raises the limit for one target, at most 4 MiB.
- **MongoDB** returns at most 100 documents and **MySQL** 1,000 rows per call.

## Time

A call has a time limit: 60 seconds by default, 600 at most. A command already running on a server may go on there.
