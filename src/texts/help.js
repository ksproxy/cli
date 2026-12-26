// The help page of ksproxy, as ksproxy --help and a wrong command show it, and the usage lines of single commands. The
// page stands here as it is printed, columns and all. It is a long text (docs/LANGUAGE.md): normal sentences, and the
// words of that page hold. src/cli/cli.js fills the holes: the start lines from the list of kinds, the kind names of
// check, and the pattern of --log-format, whose braces are no holes.

export const HELP_TEXTS = Object.freeze({
  usage: `Usage: ksproxy <command>

Commands:
  init [--project NAME]                     write a sample inventory (never overwrites)
{start}
                                            choose targets, open them, stay in the foreground
  start ... --project a,b                   run several projects in one start
  start ... --all-projects                  run every project in one start
  start ... --log-format FORMAT             the log lines as a pattern of fields, such as '{pattern}', or json
  doctor ... [NAME...]                      check each target start ... would open, then close it
  validate [--project NAME | --all-projects]
                                            check the inventory, secrets and variables; connect and run nothing
  portforward [--project a,b | --all-projects] [--all | NAME...]
                                            open your own ports, without targets; stay in the foreground
  expose (--all | --ssh a,b ... | ENTRY[,ENTRY...]) --listen HOST:PORT
        [--project a,b | --all-projects] [--new-token]
        [--tls-cert FILE --tls-key FILE]
                                            serve targets of the running sessions over HTTP on the local network
  status [--project NAME]                   show every running session and each target's state
  list [--project NAME] [KIND]              list every target the inventory files define, by project and kind
  reconnect [--project NAME] TARGET         connect one target of the running session again
  log [-n N] [--denied] [--json] [--from ADDRESS] [--project NAME]
                                            show the last N log lines (default 50)
  log ... --log-format FORMAT               the lines as a pattern of fields, such as '{pattern}', or json (as --json)
  check [--project NAME]
        {checkKinds}
        <name> <command...>
                                            say whether a command would be allowed
  mcp [--project NAME | --all-projects]     run the MCP server on stdio (started by the agent)
  mcp-template <claude|codex|gemini|cline|json> [--project NAME | --all-projects]
                                            print the command or the JSON that adds ksproxy to your agent
  token                                     show when the network token was made, expires and was last used
  token revoke                              revoke the network token at once
  secrets                                   list the names that the store remembers, with a hint or size of each
  secrets set NAME [VALUE]                  remember VALUE for NAME, or type it, hidden
  secrets set NAME --from-file PATH         remember the content of the file PATH for NAME
  secrets forget NAME                       forget the remembered value of NAME

Options:
  -h, --help                                show this help
  --version                                 show the version
  --project NAME                            use the project NAME (projects/NAME.json), or default (inventory.json)
`,
  usageCheck: 'usage: ksproxy check {project} {kinds} <name> <command...>',
  usageToken: 'usage: ksproxy token [revoke]; the token serves every project, so it takes no --project',
  usageSecrets: 'usage: ksproxy secrets [set NAME [VALUE | --from-file PATH] | forget NAME]; the store serves every project, so it takes no --project',
  usageReconnect: 'usage: ksproxy reconnect [--project NAME] TARGET',
});
