// The inventory of the e2e run: the read-only and the read-and-write entries of docs/kinds/KIND.md for every kind but
// local (ssh, postgres, mysql, oracle, sqlite, redis, mongodb, rabbitmq, http, mcp, elasticsearch, kafka, command and
// kubernetes), with the example hosts swapped for the container names, and a few entries that the docs describe
// elsewhere (jumps from docs/JUMPS.md, a "select ..." rule from docs/kinds/postgres.md). The caFile of the postgres and mysql
// examples is the CA of the run, which main.js copies there (see sql-tls.js). The rules of the examples are kept word
// for word; only the calls are adapted to what the containers have (see ssh.js), and kafka-ops has one more rule for a
// cluster of one node (see kafka.js). Each group of the run (see main.js) writes the kinds of its servers only, group b
// under "targets" and the others at the top level.
//
// The connection strings and user names from variables (uriEnv and userEnv of docs/kinds/postgres.md, mysql.md and
// redis.md): shop-db-uri and shop-db-user, crm-db-uri and crm-db-user, cache-uri, and pg-tunnel-uri through a tunnel.
//
// The service tunnels (docs/TUNNELS.md): one target of postgres, mysql, mongodb, redis, rabbitmq and elasticsearch
// each, one more of postgres with a string, and two of http (https, and plain http), with a tunnel through web1 and one jump to app1, the only server that
// allows TCP forwarding (see e2e/driver/tunnels.js). inner-db and inner-mongo are on the network back only, which the
// runner is not on; crm-db, cache, mq, grafana and es are on both networks. The sqlite target sq-tunnel has the same
// route, but works the other way ("A client on a server"): sqlite3 runs on app1 and reads a file there (see
// e2e/driver/sqlite.js).

// The jump of the tunnels: the key of the jumps example (app1 above), on web1, named by its full path. The ssh target
// app1 names it as .ssh/app_key, and its jump is in session.json by design (the ssh kind records it), so this other
// spelling is what lets the leak check show that the route of a tunnel reaches no agent-facing text.
export const TUNNEL_KEY = '/home/ops/.ssh/app_key';
export const TUNNEL_JUMP = `ssh -i ${TUNNEL_KEY} -o LogLevel=ERROR opsuser@app1`;
const ROUTE = { host: 'web1', jumps: [TUNNEL_JUMP] };
// A jump with a key on web1 that app1 does not accept.
export const WRONG_KEY_JUMP = 'ssh -i /home/ops/.ssh/wrong_key -o LogLevel=ERROR opsuser@app1';
// The keys limited on web1 (docs/TUNNELS.md, "Keys limited on the servers"; e2e/setup/secrets.sh): web1-fwd is the
// login fwd, whose key may open a stream to grafana:443 only and run no command, and web1-jmp is ops with a key whose
// one forced command is the jump text of gf-forced. Both are Host names of the runner's ssh configuration
// (tunnels.js, limitedHosts).
const FWD_ROUTE = { host: 'web1-fwd' };
const FORCED_ROUTE = { host: 'web1-jmp', jumps: [TUNNEL_JUMP] };

export const MCP_PACKAGE = '@modelcontextprotocol/server-everything@2.3.1';
// The words of the local MCP server. npx finds the package in its cache: the image ran these same words at build.
const LOCAL_SERVER = ['npx', '-y', MCP_PACKAGE];
// The server's environment: npm reads its cache only, so the run needs no network. SHOP_REGION is a plain value that
// the server must see, as the check of get-env shows.
const LOCAL_ENV = { npm_config_offline: 'true', SHOP_REGION: 'e2e' };

export const inventory = {
  ssh: [
    {
      name: 'web1',
      host: 'web1',
      description: 'shop web server, read only',
      allow: [
        'uptime',
        'df -h',
        'free -m',
        'systemctl status *',
        'journalctl -u nginx -n * --no-pager',
        'tail -n * /var/log/nginx/error.log',
      ],
    },
    {
      name: 'web1-ops',
      host: 'web1',
      description: 'shop web server, may reload and restart nginx',
      allow: [
        'uptime',
        'systemctl status *',
        'journalctl -u nginx -n * --no-pager',
        'sudo nginx -t',
        'sudo systemctl reload nginx',
        'sudo systemctl restart nginx',
      ],
    },
    {
      // docs/JUMPS.md: a server reached only through another one, with a key stored on the first.
      name: 'app1',
      host: 'web1',
      description: 'app server behind web1, read only',
      jumps: ['ssh -i .ssh/app_key -o LogLevel=ERROR opsuser@app1'],
      allow: ['uptime', 'hostname', 'systemctl status *'],
    },
    {
      // docs/kinds/ssh.md, "A saved password": the login pwuser of web1 has a password and no key. The runner's ssh
      // configuration for web1 names a key, which ksproxy leaves out: without identityFile only the password methods go.
      name: 'web1-pw',
      host: 'pwuser@web1',
      passwordEnv: 'WEB1_PASSWORD',
      description: 'shop web server, login with a saved password, read only',
      allow: ['uptime', 'hostname', 'df -h'],
    },
    {
      // The same behind a ProxyJump of ssh itself: web1 forwards a stream to app1:22 for the login jumper, which uses the
      // key of the runner. The password is for app1 only; a jump gets no passwordEnv. UserKnownHostsFile and
      // StrictHostKeyChecking name the host key of app1, as the runner's configuration has none for it.
      name: 'app1-pw',
      host: 'pwuser@app1',
      options: ['ProxyJump=jumper@web1', 'UserKnownHostsFile=/secrets/known_hosts', 'StrictHostKeyChecking=yes'],
      passwordEnv: 'APP1_PASSWORD',
      description: 'app server behind web1, login with a saved password, read only',
      allow: ['uptime', 'hostname'],
    },
  ],
  postgres: [
    {
      name: 'shop-db',
      host: 'db',
      database: 'shop',
      user: 'agent_ro',
      passwordEnv: 'SHOP_DB_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      description: 'shop database, read only',
      allow: [
        'select \\* from orders where id = *',
        'select count(\\*) from orders where status = *',
        'select id, status, total from orders where customer_id = * order by id desc limit 20',
      ],
    },
    {
      name: 'shop-db-rw',
      host: 'db',
      database: 'shop',
      user: 'agent_rw',
      passwordEnv: 'SHOP_DB_RW_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      readOnly: false,
      description: 'shop database, may change the status of an order',
      allow: [
        'select \\* from orders where id = *',
        "update orders set status = 'shipped' where id = *",
        "update orders set status = 'cancelled' where id = *",
      ],
    },
    {
      // docs/kinds/postgres.md: "select ..." allows any statement that starts with select. The login may change the status
      // column, so only the read-only transaction of this target stops a function that writes.
      name: 'shop-db-wide',
      host: 'db',
      database: 'shop',
      user: 'agent_rw',
      passwordEnv: 'SHOP_DB_RW_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      description: 'shop database, any select, read only',
      allow: ['select ...'],
    },
    {
      // docs/kinds/postgres.md, "A connection string from a variable": the whole string, with the login, in SHOP_DB_URI.
      // The entry names the CA, and the string asks for no TLS, so the call is checked against caFile as the others.
      name: 'shop-db-uri',
      uriEnv: 'SHOP_DB_URI',
      caFile: '~/certs/db-ca.pem',
      description: 'shop database from a connection string, read only',
      allow: ['select \\* from orders where id = *'],
    },
    {
      // The user name from a variable and the password from another: the name is no secret, so it is not hidden.
      name: 'shop-db-user',
      host: 'db',
      database: 'shop',
      userEnv: 'SHOP_DB_USER',
      passwordEnv: 'SHOP_DB_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      description: 'shop database, user name from a variable, read only',
      allow: ['select \\* from orders where id = *', 'select current_user'],
    },
    {
      // Through the tunnel the certificate is still checked against caFile and the real name inner-db.
      name: 'pg-tunnel',
      host: 'inner-db',
      database: 'shop',
      user: 'agent_ro',
      passwordEnv: 'SHOP_DB_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      tunnel: ROUTE,
      description: 'shop database behind app1, any select, read only',
      allow: ['select ...'],
    },
    {
      // A connection string through the tunnel: the host of the string, inner-db, is what app1 connects to.
      name: 'pg-tunnel-uri',
      uriEnv: 'SHOP_INNER_DB_URI',
      caFile: '~/certs/db-ca.pem',
      tunnel: ROUTE,
      description: 'shop database from a string behind app1, any select, read only',
      allow: ['select ...'],
    },
  ],
  mcp: [
    {
      // The read-only entry: the Jira tools of the example become two tools of the test server.
      name: 'everything',
      description: 'test MCP server over stdio, read only',
      command: LOCAL_SERVER,
      env: LOCAL_ENV,
      allow: ['echo', 'get-sum'],
    },
    {
      // The read-and-write entry: one tool allowed only with a pinned pattern on one argument, as jira_add_comment
      // with issue_key. get-env shows which environment variables the server gets.
      name: 'everything-rw',
      description: 'test MCP server over stdio, echo of SHOP messages only',
      command: LOCAL_SERVER,
      env: LOCAL_ENV,
      allow: ['get-sum', 'get-env', { tool: 'echo', arguments: { message: 'regex(SHOP-[0-9]+ .*)' } }],
    },
    {
      // "Remote server: use url, login and tokenEnv in place of command and env."
      name: 'everything-net',
      description: 'test MCP server over Streamable HTTP with a token, read only',
      url: 'https://mcp-remote:8443/mcp',
      login: 'token',
      tokenEnv: 'EVERYTHING_TOKEN',
      allow: ['echo', 'get-sum'],
    },
    {
      // "headers" and "secretHeaders" of a remote server: no login, a key in the header X-Gateway-Key, which the front of
      // the stand-in takes in place of the bearer token (e2e/setup/mcp-remote.js).
      name: 'gateway-mcp',
      description: 'test MCP server over Streamable HTTP with a secret header, read only',
      url: 'https://mcp-remote:8443/mcp',
      secretHeaders: { 'X-Gateway-Key': 'MCP_GATEWAY_KEY' },
      headers: { 'X-Client-Name': 'e2e-gateway' },
      allow: ['echo', 'get-sum'],
    },
  ],
  oracle: [
    {
      name: 'erp-db',
      host: 'oracle',
      service: 'FREEPDB1',
      user: 'agent_ro',
      passwordEnv: 'ERP_DB_PASSWORD',
      description: 'erp database, read only',
      allow: ['select \\* from orders where order_id = *', 'select count(\\*) from orders', "select sys_context('userenv', 'network_protocol') from dual"],
    },
    {
      // "select ..." on a read-only target, for the refusals that no rule opens.
      name: 'erp-wide',
      host: 'oracle',
      service: 'FREEPDB1',
      user: 'agent_ro',
      passwordEnv: 'ERP_DB_PASSWORD',
      description: 'erp database, any select, read only',
      allow: ['select ...'],
    },
    {
      name: 'erp-rw',
      host: 'oracle',
      port: 2484,
      service: 'FREEPDB1',
      user: 'agent_rw',
      passwordEnv: 'ERP_DB_RW_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      readOnly: false,
      description: 'erp database, may assign tickets',
      allow: ['select \\* from tickets where id = *', 'update tickets set assignee = * where id = *'],
    },
    {
      name: 'erp-tls',
      host: 'oracle',
      port: 2484,
      service: 'FREEPDB1',
      user: 'agent_ro',
      passwordEnv: 'ERP_DB_PASSWORD',
      tls: 'verify',
      caFile: '~/certs/db-ca.pem',
      description: 'erp database over TLS, checked certificate, read only',
      allow: ["select sys_context('userenv', 'network_protocol') from dual"],
    },
    {
      name: 'erp-require',
      host: 'oracle',
      port: 2484,
      service: 'FREEPDB1',
      user: 'agent_ro',
      passwordEnv: 'ERP_DB_PASSWORD',
      tls: 'require',
      description: 'erp database over TLS without a check, read only',
      allow: ["select sys_context('userenv', 'network_protocol') from dual"],
    },
  ],
  mysql: [
    {
      name: 'crm-db',
      host: 'crm-db',
      database: 'crm',
      user: 'agent_ro',
      passwordEnv: 'CRM_DB_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      description: 'crm database, read only',
      allow: ['show tables', 'describe customers', 'select \\* from customers where id = *'],
    },
    {
      name: 'crm-db-rw',
      host: 'crm-db',
      database: 'crm',
      user: 'agent_rw',
      passwordEnv: 'CRM_DB_RW_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      client: 'mariadb',
      readOnly: false,
      description: 'crm database, may assign and close tickets',
      allow: [
        'select \\* from tickets where id = *',
        'update tickets set assignee = * where id = *',
        "update tickets set status = 'closed' where id = *",
      ],
    },
    {
      // As shop-db-wide: "select ..." on a read-only target whose login may change tickets, so only the read-only
      // transaction stops a function that writes.
      name: 'crm-db-wide',
      host: 'crm-db',
      database: 'crm',
      user: 'agent_rw',
      passwordEnv: 'CRM_DB_RW_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      client: 'mariadb',
      description: 'crm database, any select, read only',
      allow: ['select ...'],
    },
    {
      name: 'crm-db-uri',
      uriEnv: 'CRM_DB_URI',
      caFile: '~/certs/db-ca.pem',
      description: 'crm database from a connection string, read only',
      allow: ['show tables', 'select \\* from customers where id = *'],
    },
    {
      name: 'crm-db-user',
      host: 'crm-db',
      database: 'crm',
      userEnv: 'CRM_DB_USER',
      passwordEnv: 'CRM_DB_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      description: 'crm database, user name from a variable, read only',
      allow: ['select \\* from customers where id = *'],
    },
    {
      // Neither tls nor caFile: TLS prefer, the only mode a mysql target may have through a tunnel besides require.
      // Its own login, tunnel_ro, so that its connections are told apart in the general log.
      name: 'my-tunnel',
      host: 'crm-db',
      database: 'crm',
      user: 'tunnel_ro',
      passwordEnv: 'CRM_DB_TUNNEL_PASSWORD',
      tunnel: ROUTE,
      description: 'crm database through app1, any select, read only',
      allow: ['select ...'],
    },
  ],
  // The files of shop-file, notes-file and shop-wide are on this machine, the runner: the driver makes them before
  // start, in folders of the user node, which runs start (sqlite.js, installSqliteFiles).
  sqlite: [
    {
      name: 'shop-file',
      file: '/srv/shop/shop.db',
      description: 'shop data, read only',
      allow: ['select count(\\*) from orders', 'select \\* from orders where id = *'],
    },
    {
      name: 'notes-file',
      file: '/srv/notes/notes.db',
      readOnly: false,
      description: 'notes, may mark a note done',
      allow: ['select \\* from notes where id = *', 'update notes set done = 1 where id = *'],
    },
    {
      // As shop-db-wide: "select ...", and a PRAGMA without a value, which docs/kinds/sqlite.md does not refuse. It writes,
      // and the file of shop-file may be written by the user of start, so only -readonly stops it.
      name: 'shop-wide',
      file: '/srv/shop/shop.db',
      description: 'shop data, any select, read only',
      allow: ['select ...', 'pragma incremental_vacuum'],
    },
    {
      // docs/TUNNELS.md, "A client on a server": the file is on app1, which start.sh of its image makes at each run,
      // owned by opsuser, the login that the route ends with, and read-only for it. A file on a server is always
      // read-only.
      name: 'sq-tunnel',
      file: '/srv/shop/data.db',
      tunnel: ROUTE,
      description: 'shop data behind app1, any select, read only',
      allow: ['select ...', 'pragma incremental_vacuum'],
    },
  ],
  redis: [
    {
      name: 'cache',
      host: 'cache',
      port: 6380,
      tls: true,
      userEnv: 'REDIS_USER',
      passwordEnv: 'REDIS_PASSWORD',
      description: 'session cache, read only',
      allow: ['GET *', 'TTL *', 'HGETALL *', 'SCAN * MATCH session:* COUNT 100', 'INFO ...'],
    },
    {
      name: 'cache-ops',
      host: 'cache',
      port: 6380,
      tls: true,
      userEnv: 'REDIS_OPS_USER',
      passwordEnv: 'REDIS_OPS_PASSWORD',
      description: 'cache, may clear pages and switch new-checkout',
      allow: [
        'GET *',
        'TTL *',
        'regex(DEL cache:page:[a-z0-9-]+)',
        'SET feature:new-checkout on',
        'SET feature:new-checkout off',
      ],
    },
    {
      // The whole string from CACHE_URI: rediss:// needs "tls": true on the entry, and the certificate is checked.
      name: 'cache-uri',
      uriEnv: 'CACHE_URI',
      tls: true,
      description: 'session cache from a connection string, read only',
      allow: ['GET *', 'TTL *'],
    },
    {
      // The stream of the tunnel is the socket; TLS is checked against the real name cache.
      name: 'rds-tunnel',
      host: 'cache',
      port: 6380,
      tls: true,
      userEnv: 'REDIS_USER',
      passwordEnv: 'REDIS_PASSWORD',
      tunnel: ROUTE,
      description: 'session cache through app1, read only',
      allow: ['GET *'],
    },
  ],
  mongodb: [
    {
      name: 'orders-db',
      uriEnv: 'ORDERS_MONGO_URI',
      database: 'shop',
      description: 'orders, read only',
      allow: ['find orders', 'count orders', 'aggregate orders', 'listCollections'],
    },
    {
      name: 'orders-rw',
      uriEnv: 'ORDERS_MONGO_RW_URI',
      database: 'shop',
      writes: true,
      description: 'orders, may update orders and add notes',
      allow: ['find orders', 'count orders', 'update orders', 'insert order_notes'],
    },
    {
      // The host of the connection string, inner-mongo, is what app1 connects to.
      name: 'mgo-tunnel',
      uriEnv: 'ORDERS_MONGO_TUNNEL_URI',
      database: 'shop',
      tunnel: ROUTE,
      description: 'orders behind app1, read only',
      allow: ['find orders', 'count orders'],
    },
  ],
  rabbitmq: [
    {
      name: 'mq-prod',
      url: 'https://mq:15671',
      userEnv: 'MQ_USER',
      passwordEnv: 'MQ_PASSWORD',
      description: 'management API, read only',
      allow: ['GET /api/overview', 'GET /api/nodes', 'GET /api/queues/%2F/...', 'GET /api/exchanges/%2F/...'],
    },
    {
      // Through the tunnel the certificate is still checked against the real name mq.
      name: 'mq-tunnel',
      url: 'https://mq:15671',
      userEnv: 'MQ_USER',
      passwordEnv: 'MQ_PASSWORD',
      tunnel: ROUTE,
      description: 'management API through app1, read only',
      allow: ['GET /api/overview'],
    },
    {
      name: 'mq-ops',
      url: 'https://mq:15671',
      userEnv: 'MQ_OPS_USER',
      passwordEnv: 'MQ_OPS_PASSWORD',
      description: 'management API, may set up orders-retry',
      allow: [
        'GET /api/overview',
        'GET /api/queues/%2F/...',
        'PUT /api/queues/%2F/orders-retry +body',
        'POST /api/bindings/%2F/e/orders/q/orders-retry +body',
      ],
    },
  ],
  http: [
    {
      // "auth.scheme" with tokenEnv, "secretHeaders" and "headers" together: the stand-in reads the word Token, the two
      // keys and the tenant, and answers GET /api/wide only when all of them are right.
      name: 'gf-wide',
      baseUrl: 'https://grafana',
      auth: { scheme: 'Token', tokenEnv: 'GRAFANA_WIDE_TOKEN' },
      secretHeaders: { 'X-Team-Key': 'GRAFANA_TEAM_KEY', 'X-Org-Key': 'GRAFANA_ORG_KEY' },
      headers: { 'X-Tenant': 'shop-eu' },
      description: 'dashboards with a Token scheme and extra headers, read only',
      allow: ['GET /api/wide', 'GET /api/search'],
    },
    {
      name: 'grafana',
      baseUrl: 'https://grafana',
      auth: { bearerEnv: 'GRAFANA_TOKEN' },
      description: 'dashboards, read only',
      allow: ['GET /api/search', 'GET /api/dashboards/uid/*', 'GET /api/annotations'],
    },
    {
      name: 'grafana-notes',
      baseUrl: 'https://grafana',
      auth: { bearerEnv: 'GRAFANA_NOTES_TOKEN' },
      description: 'dashboards, may add annotations',
      allow: ['GET /api/search', 'GET /api/dashboards/uid/*', 'GET /api/annotations', 'POST /api/annotations +body'],
    },
    {
      // The stream of the tunnel is the socket of the request; the certificate is checked against the real name
      // grafana, which is also the Host header.
      name: 'gf-tunnel',
      baseUrl: 'https://grafana',
      auth: { bearerEnv: 'GRAFANA_TOKEN' },
      tunnel: ROUTE,
      description: 'dashboards through app1, read only',
      allow: ['GET /api/search'],
    },
    {
      // Plain http through the tunnel: start warns, and the check of doctor and of the trial is OPTIONS *.
      name: 'gf-plain',
      baseUrl: 'http://grafana',
      auth: { bearerEnv: 'GRAFANA_TOKEN' },
      tunnel: ROUTE,
      description: 'dashboards in plain http through app1, read only',
      allow: ['GET /api/search'],
    },
    {
      // Without jumps, through the key of fwd that may forward to grafana:443 only.
      name: 'gf-fwd',
      baseUrl: 'https://grafana',
      auth: { bearerEnv: 'GRAFANA_TOKEN' },
      tunnel: FWD_ROUTE,
      description: 'dashboards through a limited key, read only',
      allow: ['GET /api/search'],
    },
    {
      // With the jump, through the key of ops whose forced command is this route's jump text.
      name: 'gf-forced',
      baseUrl: 'https://grafana',
      auth: { bearerEnv: 'GRAFANA_TOKEN' },
      tunnel: FORCED_ROUTE,
      description: 'dashboards through app1, read only',
      allow: ['GET /api/search'],
    },
    {
      // The same key with a jump whose key app1 does not accept: web1 runs its forced command instead.
      name: 'gf-badjump',
      baseUrl: 'https://grafana',
      auth: { bearerEnv: 'GRAFANA_TOKEN' },
      tunnel: { host: 'web1-jmp', jumps: [WRONG_KEY_JUMP] },
      description: 'dashboards through app1, read only',
      allow: ['GET /api/search'],
    },
  ],
  elasticsearch: [
    {
      name: 'es-logs',
      url: 'https://es:9200',
      apiKeyEnv: 'ES_LOGS_API_KEY',
      description: 'logs, read only',
      allow: [
        'GET /_cluster/health',
        'GET /_cat/indices',
        'GET /*/_mapping',
        'POST /*/_search +body',
        'POST /*/_count +body',
      ],
    },
    {
      name: 'search-rw',
      url: 'https://es:9200',
      userEnv: 'ES_SEARCH_USER',
      passwordEnv: 'ES_SEARCH_PASSWORD',
      description: 'products index, may update documents',
      allow: [
        'GET /_cluster/health',
        'POST /products/_search +body',
        'GET /products/_doc/*',
        'POST /products/_update/* +body',
      ],
    },
    {
      // Through the tunnel the certificate is still checked against the real name es.
      name: 'es-tunnel',
      url: 'https://es:9200',
      apiKeyEnv: 'ES_LOGS_API_KEY',
      tunnel: ROUTE,
      description: 'logs through the jump, read only',
      allow: ['GET /_cluster/health'],
    },
  ],
  cassandra: [
    {
      name: 'events-db',
      host: 'cassandra',
      keyspace: 'events',
      user: 'agent_ro',
      passwordEnv: 'EVENTS_DB_PASSWORD',
      caFile: '~/certs/db-ca.pem',
      description: 'events keyspace, read only',
      allow: ['describe tables', 'select \\* from clicks where day = *'],
    },
    {
      name: 'events-plain', host: 'cassandra', user: 'agent_ro', passwordEnv: 'EVENTS_DB_PASSWORD', description: 'events, plain', allow: ['select \\* from events.clicks where day = *'],
    },
    {
      name: 'events-require', host: 'cassandra', keyspace: 'events', user: 'agent_ro', passwordEnv: 'EVENTS_DB_PASSWORD', tls: 'require', description: 'events, TLS', allow: ['select \\* from clicks where day = *'],
    },
    {
      name: 'events-rw',
      host: 'cassandra',
      keyspace: 'events',
      user: 'agent_rw',
      passwordEnv: 'EVENTS_DB_RW_PASSWORD',
      readOnly: false,
      caFile: '~/certs/db-ca.pem',
      description: 'events, may mark a click seen',
      allow: ['select \\* from clicks where day = *', 'update clicks set seen = true where day = * and n = *'],
    },
    {
      name: 'events-denied',
      host: 'cassandra',
      keyspace: 'events',
      user: 'agent_ro',
      passwordEnv: 'EVENTS_DB_PASSWORD',
      readOnly: false,
      caFile: '~/certs/db-ca.pem',
      description: 'events, a rule that the login may not use',
      allow: ['update clicks set seen = true where day = * and n = *'],
    },
  ],
  kafka: [
    {
      name: 'kafka-prod',
      bootstrap: 'kafka:9093',
      clientConfig: '~/secrets/kafka-read.properties',
      binDir: '/opt/kafka/bin',
      description: 'production cluster, read only',
      allow: ['topics --list', 'topics --describe --topic *', 'groups --list', 'groups --describe --group *'],
    },
    {
      name: 'kafka-ops',
      bootstrap: 'kafka:9093',
      clientConfig: '~/secrets/kafka-ops.properties',
      binDir: '/opt/kafka/bin',
      writes: true,
      description: 'production cluster, may create orders-retry and reset billing',
      allow: [
        'topics --list',
        'topics --describe --topic *',
        'groups --describe --group *',
        'topics --create --topic orders-retry --partitions 6 --replication-factor 3',
        'groups --reset-offsets --group billing --topic orders --to-latest --execute',
        // Not in the example: the cluster of the run has one node, so a topic can have one copy of each partition only.
        'topics --create --topic orders-retry --partitions 6 --replication-factor 1',
      ],
    },
  ],
  kubernetes: [
    {
      // The kubeconfig holds a token of this run for the ServiceAccount lab-viewer of shop, which has the role view
      // there only (see e2e/images/k3s/shop.yaml); the driver copies it here from the volume kube.
      name: 'lab',
      kubeconfig: '~/.kube/lab-viewer.yaml',
      proxyPort: 8001,
      description: 'lab cluster, read only',
      allow: ['get ...', 'describe ...', 'logs ...', 'top pods ...', 'events ...'],
    },
    {
      // lab-deployer: view in shop, and a role that may restart and scale the deployment web only.
      name: 'lab-deploy',
      kubeconfig: '~/.kube/lab-deployer.yaml',
      proxyPort: 8002,
      description: 'lab cluster, may restart and scale shop/web',
      allow: [
        'get ...',
        'describe ...',
        'logs ...',
        'rollout status deployment/web -n shop',
        'rollout restart deployment/web -n shop',
        'regex(scale deployment/web --replicas=[1-5] -n shop)',
      ],
    },
    {
      // Not an example: the identity of lab-deploy, which may also exec in the pods of shop, and a rule that writes
      // exec, so that the gate and the proxy of this target let exec through (docs/kinds/kubernetes.md).
      name: 'lab-exec',
      kubeconfig: '~/.kube/lab-deployer.yaml',
      proxyPort: 8003,
      description: 'lab cluster, may run a command in a pod of shop',
      allow: ['get ...', 'exec ...'],
    },
  ],
  command: [
    {
      name: 'gh-shop',
      program: 'gh',
      env: { GH_TOKEN: { fromEnv: 'SHOP_GH_READ_TOKEN' } },
      description: 'issues and pull requests of example/shop, read only',
      allow: [
        'issue list -R example/shop',
        'issue view * -R example/shop',
        'pr list -R example/shop',
        'pr view * -R example/shop',
        'pr checks * -R example/shop',
      ],
    },
    {
      name: 'gh-triage',
      program: 'gh',
      env: { GH_TOKEN: { fromEnv: 'SHOP_GH_TRIAGE_TOKEN' } },
      description: 'issues of example/shop, may set two labels',
      allow: [
        'issue list -R example/shop',
        'issue view * -R example/shop',
        'regex(issue edit [0-9]+ (--add-label|--remove-label) (bug|needs-info) -R example/shop)',
      ],
    },
  ],
};

// The project cass of e2e/driver/cassandra.js: the certificate of the server holds the name cassandra only, and the
// tunnelled target is checked against it through the tunnel.
const cassandraTarget = (name, extra) => ({
  name, host: 'cassandra', keyspace: 'events', user: 'agent_ro', passwordEnv: 'EVENTS_DB_PASSWORD', allow: ['select \\* from clicks where day = *'], ...extra,
});
export const CASSANDRA_PROJECT = {
  cassandra: [
    cassandraTarget('events-wrong-ca', { caFile: '~/certs/other-ca.pem' }),
    cassandraTarget('events-wrong-name', { host: 'cassandra-alias', caFile: '~/certs/db-ca.pem' }),
    cassandraTarget('events-tunnel', { caFile: '~/certs/db-ca.pem', tunnel: ROUTE }),
  ],
};
