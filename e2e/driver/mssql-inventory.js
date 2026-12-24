// The inventory of group m (see e2e/driver/mssql.js): the server mssql, which takes a connection with and without TLS,
// and mssql-forced, which demands encryption. Both have a certificate of the CA of the run for their name. main of the
// driver copies that CA to CA_FILE and a CA that signed nothing to OTHER_CA_FILE. On a machine that runs the two
// servers itself, E2E_MSSQL and E2E_MSSQL_FORCED are their HOST:PORT, and E2E_NO_TUNNEL leaves out the tunnelled
// target, which needs the ssh servers of the run.
import os from 'node:os';
import path from 'node:path';

export const CA_FILE = path.join(os.homedir(), 'certs', 'mssql-ca.pem');
export const OTHER_CA_FILE = path.join(os.homedir(), 'certs', 'other-ca.pem');
const ROUTE = { host: 'web1', jumps: ['ssh -i /home/ops/.ssh/app_key -o LogLevel=ERROR opsuser@app1'] };

export function mssqlInventory(env = {}) {
  const at = (address) => {
    const [host, port] = address.split(':');
    return { host, ...(port === undefined ? {} : { port: Number(port) }) };
  };
  const forced = at(env.E2E_MSSQL_FORCED ?? 'mssql-forced');
  const target = (name, more) => ({
    name, ...at(env.E2E_MSSQL ?? 'mssql'), database: 'shop', user: 'agent_ro', passwordEnv: 'MSSQL_RO_PASSWORD', allow: ['select ...', 'with ...', '( select 1 ) union ( select 2 )', '( ( select 1 ) )'], ...more,
  });
  return {
    mssql: [
      target('ms-verify', { caFile: CA_FILE }),
      target('ms-require', { tls: 'require' }),
      target('ms-none'),
      target('ms-bad-ca', { caFile: OTHER_CA_FILE }),
      target('ms-rw', {
        user: 'agent_rw', passwordEnv: 'MSSQL_RW_PASSWORD', caFile: CA_FILE, readOnly: false, allow: ['select ...', 'update dbo.orders set name = * where id = *'],
      }),
      // The owner of the database, for what a second statement may and may not do under open rules.
      target('ms-owner', {
        user: 'agent_test', passwordEnv: 'MSSQL_TEST_PASSWORD', caFile: CA_FILE, readOnly: false,
        allow: ['create ...', 'alter ...', 'drop table ...', 'drop procedure ...', 'insert ...', 'update ...', 'delete ...', 'merge ...', 'select ...', 'with ...', 'select 1 drop table dbo.copy'],
      }),
      ...(env.E2E_NO_TUNNEL === undefined ? [target('ms-tunnel', { caFile: CA_FILE, tunnel: ROUTE })] : []),
      target('ms-wrong-login', { tls: 'require', passwordEnv: 'MSSQL_WRONG_PASSWORD' }),
      target('ms-forced-require', { ...forced, tls: 'require' }),
      target('ms-forced-none', forced),
    ],
  };
}

export const MSSQL_INVENTORY = mssqlInventory();
