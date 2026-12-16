# Examples: a read-only and a read-and-write target for each kind

The page of each kind gives two inventory entries for it, under "Examples". The first lets the agent look but change nothing. The second also allows a few chosen changes, and nothing more. Copy the one you need and change the names.

How to read the examples:

- **One entry per block.** Each JSON block is one entry. Put it in the array of its kind under `targets` in `inventory.json`, for example `"postgres": [ { ... } ]`. The two entries of a kind have different names, so you can keep both.
- **Everything else is refused.** A call runs when a rule, a listed program or the reviewer allows it, and no fixed refusal applies. An entry without `allow` refuses every call.
- **Each example has sample calls.** They are written as `ksproxy check` takes them, with the answer it gives: allowed (exit 0) or refused (exit 1). The word after `check` is the flag of the kind (`kube`, `pg`, `mongo` and so on), or `mcp`. `ksproxy check` opens nothing and contacts nothing; for a `local`, `command` or `kafka` target it first looks for the folder, the program, or the client programs and the client file. The tests of ksproxy run every sample of these pages.
- **Quotes are for your shell.** A SQL statement, a JSON document or a word with `*` is quoted, so that the shell passes it unchanged.
- **The account is the real boundary.** Rules match the words of a call. They do not understand what the call does. Give each target a login, a role or a token that can do only what its rules allow; the rules are a second lock.
- **No secret in the inventory.** A credential is always named, never written: an environment variable (`passwordEnv`, `tokenEnv`, `fromEnv` and the like) that `ksproxy start` reads, which may be a command of your password manager (see [SECRETS.md](SECRETS.md)), and for `postgres`, `mysql` and `redis` also the whole connection string (`uriEnv`) or the user name (`userEnv`), or a file you name, such as a kubeconfig or a Kafka client file.
- **Made-up values.** Hosts end in `example.com`, and names such as `web1`, `shop` and `orders` are examples.

| Kind | Read-only | Read and write |
|---|---|---|
| [ssh](kinds/ssh.md#examples) | status and logs of a web server | also reload or restart nginx |
| [kubernetes](kinds/kubernetes.md#examples) | look at a cluster | also restart and scale one deployment |
| [local](kinds/local.md#examples) | look at a repository | also change files in one folder |
| [http](kinds/http.md#examples) | read Grafana dashboards | also add annotations |
| [command](kinds/command.md#examples) | read issues with the GitHub CLI | also set two labels |
| [elasticsearch](kinds/elasticsearch.md#examples) | search log indices | also update documents of one index |
| [rabbitmq](kinds/rabbitmq.md#examples) | read queues and nodes | also set up one retry queue |
| [redis](kinds/redis.md#examples) | read keys | also clear cached pages and switch one flag |
| [postgres](kinds/postgres.md#examples) | read orders | also set the status of one order |
| [mysql](kinds/mysql.md#examples) | read customers | also assign and close tickets |
| [sqlite](kinds/sqlite.md#examples) | read orders from a file | also mark notes done |
| [mongodb](kinds/mongodb.md#examples) | read orders | also update orders and add notes |
| [kafka](kinds/kafka.md#examples) | describe topics and groups | also create one topic and reset one group |
| [mcp](kinds/mcp.md#examples) | read Jira issues | also comment on issues of one project |
