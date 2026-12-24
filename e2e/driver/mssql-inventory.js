// The inventory of group m (see e2e/driver/mssql.js): the server mssql, which takes a connection with and without TLS,
// and mssql-forced, which demands encryption. Both have a certificate of the CA of the run for their name. main of the
// driver copies that CA to CA_FILE and a CA that signed nothing to OTHER_CA_FILE.
export const CA_FILE = '/home/node/certs/mssql-ca.pem';
export const OTHER_CA_FILE = '/home/node/certs/other-ca.pem';
const ROUTE = { host: 'web1', jumps: ['ssh -i /home/ops/.ssh/app_key -o LogLevel=ERROR opsuser@app1'] };

const target = (name, more) => ({
  name, host: 'mssql', database: 'shop', user: 'agent_ro', passwordEnv: 'MSSQL_RO_PASSWORD', allow: ['select ...', 'with ...', 'regex(\\( .*)'], ...more,
});

export const MSSQL_INVENTORY = {
  mssql: [
    target('ms-verify', { caFile: CA_FILE }),
    target('ms-require', { tls: 'require' }),
    target('ms-none'),
    target('ms-bad-ca', { caFile: OTHER_CA_FILE }),
    target('ms-rw', {
      user: 'agent_rw', passwordEnv: 'MSSQL_RW_PASSWORD', caFile: CA_FILE, readOnly: false, allow: ['select ...', 'update dbo.orders set name = * where id = *'],
    }),
    target('ms-tunnel', { caFile: CA_FILE, tunnel: ROUTE }),
    target('ms-wrong-login', { tls: 'require', passwordEnv: 'MSSQL_WRONG_PASSWORD' }),
    target('ms-forced-require', { host: 'mssql-forced', tls: 'require' }),
    target('ms-forced-none', { host: 'mssql-forced' }),
  ],
};
