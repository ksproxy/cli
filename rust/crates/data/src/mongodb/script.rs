//! The only code mongosh ever runs for the mongodb kind (src/kinds/mongodb/script.js), the same text for every call:
//! nothing in it comes from the agent, the inventory or the environment. What changes from call to call travels as data
//! in the client's environment: MGO_URI, MGO_DB, MGO_DOC and MGO_READ.

pub const FIXED_SCRIPT: &str = concat!(
    "try {",
    "\n  const target = connect(process.env.MGO_URI).getSiblingDB(process.env.MGO_DB);",
    "\n  const read = { readPreference: process.env.MGO_READ === '1' ? target.getMongo().getReadPref() : 'primary' };",
    "\n  const reply = target.runCommand(EJSON.parse(process.env.MGO_DOC), read);",
    "\n  const cursor = reply.cursor;",
    "\n  if (cursor && String(cursor.id) !== '0') {",
    "\n    let closed = false;",
    "\n    try {",
    "\n      const kill = target.runCommand({ killCursors: cursor.ns.slice(cursor.ns.indexOf('.') + 1), cursors: [cursor.id] }, read);",
    "\n      closed = Array.isArray(kill.cursorsKilled) && kill.cursorsKilled.length > 0;",
    "\n    } catch {}",
    "\n    cursor.id = 0;",
    "\n    process.stderr.write('more results exist: only the first batch is shown' + (closed ? ' and the cursor was closed\\n' : '; the cursor ends on the server by itself\\n'));",
    "\n  }",
    "\n  void process.stdout.write(EJSON.stringify(reply, null, 2) + '\\n');",
    "\n} catch (err) {",
    "\n  process.stderr.write('error: ' + String(err.codeName || err.name || 'Error') + ': ' + String(err.message) + '\\n');",
    "\n  quit(1);",
    "\n}",
);

/// The arguments of every call: no connection at start, no banner, no rc file, and the fixed script.
pub const CLIENT_ARGS: [&str; 5] = ["--nodb", "--quiet", "--norc", "--eval", FIXED_SCRIPT];
