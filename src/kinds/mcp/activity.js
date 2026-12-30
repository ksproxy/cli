import { hideSecrets } from '../engines/http.js';
import { cleanLine, shownText } from '../engines/mcp-client.js';
import { sayText } from '../../texts/say.js';

// The line of start -v for one request that ksproxy sent to an MCP server (onActivity of src/kinds/engines/mcp-client.js):
// the step, the HTTP status, the milliseconds, and an outcome from a fixed list, never a text of the server. The one
// piece that the server writes is the name of a tool in a tools/call; it is cleaned, clipped and hidden like any server
// text. The whole line is hidden once more with the texts of the target. It goes to the start terminal only, through
// ctx.say: never to the audit log, a file, the page or the agent. No URL, host, header, argument or answer is in it.

const TOOL_CHARS = 64;
const STEP_WIDTH = 24;
const STATUS_WIDTH = 8;
const MS_WIDTH = 8;

// The outcome as a fixed text. http gives the status of the response again, as the status column does.
function outcomeText({ outcome, status }) {
  switch (outcome.kind) {
    case 'answered': return 'answered';
    case 'tools': return `${outcome.count} ${outcome.count === 1 ? 'tool' : 'tools'}`;
    case 'rpc': return outcome.code === null ? 'JSON-RPC error' : `JSON-RPC error ${outcome.code}`;
    case 'http': return `HTTP ${status}`;
    case 'timeout': return sayText('svcActivityTimeout', { n: Math.ceil(outcome.limitMs / 1000) });
    case 'cutOff': return 'answer cut off';
    case 'tooLarge': return 'answer too large';
    case 'notJson': return 'answer not JSON';
    case 'unreachable': return outcome.reason ?? sayText('svcActivityNoAnswer');
    default: return sayText('svcActivityNoAnswer');
  }
}

// The text of the line after the target: STEP  STATUS  MS  OUTCOME. hidden: the texts to hide, as they are now.
export function activityText(info, hidden) {
  let step = info.step === 'tools/call' && typeof info.tool === 'string'
    ? `tools/call ${shownText(info.tool, { hidden, max: TOOL_CHARS, clean: cleanLine })}`
    : info.step;
  if (info.again !== undefined) step = `${step} (${info.again})`;
  const status = info.status === null ? '-' : `HTTP ${info.status}`;
  const line = [
    step.padEnd(STEP_WIDTH),
    status.padEnd(STATUS_WIDTH),
    `${info.ms} ms`.padStart(MS_WIDTH),
    outcomeText(info),
  ].join('  ');
  return hideSecrets(line, hidden);
}

// The onActivity of a target's connect, or undefined: only with -v (ctx.verbose), so that nothing is built without it.
// hiddenNow gives the texts to hide at the time of the line (a login adds each token it gets); say is ctx.say.
export function activityOf(verbose, say, hiddenNow) {
  if (verbose !== true) return undefined;
  return (info) => say(activityText(info, hiddenNow()));
}
