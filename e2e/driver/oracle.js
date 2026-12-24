// The oracle kind against Oracle Database Free with sqlplus of the Instant Client: the reads and the write of the
// examples of docs/kinds/oracle.md, the refusals of ksproxy, TLS through the relay of ksproxy against a TCPS listener,
// and the certificates that must not verify. The seed is in e2e/images/oracle/seed.sh.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { doctor } from './doctor.js';
import { clip } from './lib.js';

const PROTOCOL = "select sys_context('userenv', 'network_protocol') from dual";

export async function oracleScenario({ checks, agent }) {
  const query = (target, statement) => agent.call('oracle_query', { target, query: statement });
  const allowed = async (target, statement, expect, name = `allowed: ${statement}`) => {
    const answer = await query(target, statement);
    checks.check(name, !answer.isError && answer.text.startsWith('exit code: 0') && answer.text.includes(expect), clip(answer.text));
  };
  const refused = async (target, statement, why, reason, name = `refused: ${statement} (${why})`) => {
    const answer = await query(target, statement);
    checks.check(name, answer.isError && answer.text.startsWith(`REFUSED (oracle ${target}): `) && answer.text.includes(reason), clip(answer.text));
  };

  checks.begin('oracle: erp-db, read only (agent_ro)');
  await allowed('erp-db', 'select * from orders where order_id = 7', '"7","open"');
  await allowed('erp-db', 'select count(*) from orders', '"20"');
  await refused('erp-db', 'select * from orders where order_id = 7 or 1 = 1', 'the statement has more words than the rule', 'not on the allowlist');
  await refused('erp-wide', 'delete from orders where order_id = 7', 'read only', 'this target is read-only', 'refused: a write on a read-only target');
  await refused('erp-wide', 'select * from orders for update', 'locks rows', 'this target is read-only');
  await refused('erp-wide', 'select shop.seq.nextval from dual', 'moves a sequence', 'this target is read-only');
  await refused('erp-wide', 'host ls', 'a command of sqlplus', 'does not start a statement that sqlplus sends');
  await refused('erp-wide', `select '${'x'.repeat(3990)}' from dual`, 'longer than sqlplus reads', 'at most 4000 bytes', 'refused: a statement over the byte limit');
  await allowed('erp-wide', 'select count(*) from orders', '"20"', 'the refused calls changed nothing');
  // The database of the image has AL32UTF8, which reads no character as a quote.
  await allowed('erp-wide', "select count(*) from orders where status = '\uff07'", '"0"', 'a character outside ASCII passes on a Unicode database');

  checks.begin('oracle: erp-rw, may assign tickets (agent_rw), tls verify');
  await allowed('erp-rw', "update tickets set assignee = 'ops-team' where id = 7", '1 row updated.');
  await allowed('erp-rw', 'select * from tickets where id = 7', '"7","ops-team"');
  await refused('erp-rw', 'delete from tickets where id = 7', 'no rule allows delete', 'not on the allowlist');

  checks.begin('oracle: TLS, made by ksproxy, against the TCPS listener');
  await allowed('erp-db', PROTOCOL, '"tcp"', 'without tls the connection is plain');
  await allowed('erp-tls', PROTOCOL, '"tcps"', 'tls verify with the private CA of the run');
  await allowed('erp-require', PROTOCOL, '"tcps"', 'tls require');

  // Targets that must not open, in a project folder of their own, through doctor.
  const base = fs.mkdtempSync(path.join(os.tmpdir(), 'ks-ora-'));
  const bad = (name, host, caFile) => ({
    name, host, port: 2484, service: 'FREEPDB1', user: 'agent_ro', passwordEnv: 'ERP_DB_PASSWORD', tls: 'verify', caFile, allow: ['select ...'],
  });
  fs.writeFileSync(path.join(base, 'inventory.json'), JSON.stringify({
    targets: { oracle: [bad('erp-wrong-ca', 'oracle', '/secrets/other-ca.crt'), bad('erp-wrong-name', 'oracle-other', '/secrets/ca.crt')] },
  }), { mode: 0o600 });
  const { code, text } = await doctor([], {
    KSPROXY_CONFIG_DIR: base, KSPROXY_STATE_DIR: path.join(base, 'st'), ERP_DB_PASSWORD: fs.readFileSync('/secrets/erp_db_password', 'utf8').trim(),
  });
  for (const name of ['erp-wrong-ca', 'erp-wrong-name']) {
    checks.check(`${name}: the certificate did not verify`, code === 1 && new RegExp(`${name} +FAIL +the server's TLS certificate did not verify`).test(text), clip(text));
  }
  fs.rmSync(base, { recursive: true, force: true });
}
