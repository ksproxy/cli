// The cassandra kind against Cassandra 5.0 with the cqlsh of Apache Cassandra 6.2.2 (docs/kinds/cassandra.md). The
// server takes plain and TLS connections on one port, with the certificate of the run for the name cassandra, which is
// no CA of the system: events-db names it in caFile. events.clicks is seeded with two rows (e2e/images/cassandra/start.sh).
// A project of its own, cass, has a target with the CA of another run, one that names the server by a name that the
// certificate does not hold, and one through web1 and one jump to app1, which checks the certificate through the
// tunnel.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { doctor } from './doctor.js';
import { CASSANDRA_PROJECT as PROJECT_INVENTORY } from './inventory.js';
import { StdioClient, clip } from './lib.js';
import { STATE, startPlain } from './session.js';

const HOME = os.homedir();
const PROJECT = 'cass';
const OTHER_CA = path.join(HOME, 'certs', 'other-ca.pem');
const CERT = "the server's TLS certificate did not verify";
const CA_WAY = 'the certificate was checked against the CA in "caFile" and the "host" of this target; check that "caFile" names the CA that signed it, and that the certificate names this host';
// A row of the output of cqlsh: its values, each after a "|".
const row = (...values) => new RegExp(`\\n *${values.join(' *\\| *')} *\\n`);
const escaped = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

export async function cassandraScenario({ checks, agent }) {
  const query = (target, statement) => agent.call('cassandra_query', { target, query: statement });
  const allowed = async (target, statement, expect, name = `${target}: ${statement}`) => {
    const answer = await query(target, statement);
    checks.check(name, !answer.isError && answer.text.startsWith('exit code: 0') && expect(answer.text), clip(answer.text));
  };
  const refused = async (target, statement, reason) => {
    const answer = await query(target, statement);
    checks.check(`refused: ${statement}`, answer.isError && answer.text.startsWith(`REFUSED (cassandra ${target}): `)
      && answer.text.includes(reason), clip(answer.text));
  };
  const read = "select * from clicks where day = '2026-12-24'";

  checks.begin('cassandra: events-db, read only, TLS verify with caFile (agent_ro)');
  await allowed('events-db', read, (text) => row('2026-12-24', 1, 'False').test(text));
  await allowed('events-db', 'describe tables', (text) => text.includes('clicks'));
  await refused('events-db', "insert into clicks (day, n, seen) values ('2026-12-24', 3, true)", '"insert" can change data or the schema, and this target is read-only');
  await refused('events-db', "copy clicks to 'clicks.csv'", '"copy" is a command of cqlsh, not CQL');
  await refused('events-db', 'select * from clicks', 'not on the allowlist');

  checks.begin('cassandra: events-plain, without tls and without keyspace; events-require, TLS without a check');
  await allowed('events-plain', "select * from events.clicks where day = '2026-12-24'", (text) => row('2026-12-24', 2, 'False').test(text));
  await allowed('events-require', read, (text) => row('2026-12-24', 1, 'False').test(text));

  checks.begin('cassandra: events-rw, may change a row (agent_rw); events-denied, whose login may not (agent_ro)');
  const write = "update clicks set seen = true where day = '2026-12-24' and n = 1";
  const denied = await query('events-denied', write);
  checks.check('the server refuses the write of agent_ro', denied.isError && denied.text.includes('Unauthorized'), clip(denied.text));
  await allowed('events-rw', read, (text) => row('2026-12-24', 1, 'False').test(text), 'no refused write changed a row');
  await allowed('events-rw', write, () => true);
  await allowed('events-rw', read, (text) => row('2026-12-24', 1, 'True').test(text), 'the write of events-rw changed the row');
}

// A row of the table of start, and a line of doctor.
const rowOf = (name, status, text = '') => new RegExp(`(^|\n)cass +${status} +${escaped(name)}( [^\n]*)?${text === '' ? '' : ` +${escaped(text)}`}\n`);
const lineOf = (name, status, text) => new RegExp(`cass +${escaped(name)} +${status === null ? '' : `${status} +`}${escaped(text)}\n`);

// The project cass, through doctor and start, and one read through its tunnel. Gives the output of both, for the leak
// check.
export async function cassandraProjectScenario({ checks, env }) {
  const projects = path.join(HOME, '.config', 'ksproxy', 'projects');
  fs.mkdirSync(projects, { recursive: true, mode: 0o700 });
  fs.mkdirSync(path.dirname(OTHER_CA), { recursive: true, mode: 0o700 });
  fs.copyFileSync('/secrets/other-ca.crt', OTHER_CA);
  fs.writeFileSync(path.join(projects, `${PROJECT}.json`), `${JSON.stringify(PROJECT_INVENTORY, null, 2)}\n`, { mode: 0o600 });

  checks.begin('cassandra project: a wrong CA, a wrong host name and a tunnel');
  const ran = await doctor(['--project', PROJECT], env);
  checks.check('doctor fails, and only events-tunnel is OK', ran.code === 1 && ran.text.includes('1 of 3 targets OK')
    && lineOf('events-tunnel', 'OK', 'select release_version from system.local answered').test(ran.text), ran.text);
  for (const name of ['events-wrong-ca', 'events-wrong-name']) {
    checks.check(`${name}: FAIL, ${CERT}`, lineOf(name, 'FAIL', CERT).test(ran.text), ran.text);
    checks.check(`${name}: the way out names "caFile"`, lineOf(name, null, CA_WAY).test(ran.text), ran.text);
  }
  const started = await startPlain(env, ['--project', PROJECT]);
  const text = started.output();
  checks.check('start opens events-tunnel', rowOf('events-tunnel', 'UP').test(text), text);
  for (const name of ['events-wrong-ca', 'events-wrong-name']) {
    checks.check(`${name}: SKIPPED, ${CERT}`, rowOf(name, 'SKIPPED', CERT).test(text), text);
  }
  const config = JSON.parse(fs.readFileSync(path.join(STATE, 'p', PROJECT, 'session', 'mcp.json'), 'utf8')).mcpServers.ksproxy;
  const agent = new StdioClient(config.command, config.args, { PATH: process.env.PATH, HOME });
  await agent.request('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'e2e-driver', version: '1.0' } });
  agent.notify('notifications/initialized');
  const answer = await agent.call('cassandra_query', { target: 'events-tunnel', query: "select * from clicks where day = '2026-12-24'" });
  checks.check('events-tunnel: a read through web1 and app1, TLS verify', !answer.isError && row('2026-12-24', 2, 'False').test(answer.text), clip(answer.text));
  await agent.close();
  const how = await started.stop();
  checks.check('SIGINT stops start', how.code === 0, JSON.stringify(how));
  return [ran.text, text, agent.seen.join('\n')];
}
