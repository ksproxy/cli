// The only code mongosh ever runs for the mongodb kind. It is the same text for every call: nothing in it comes
// from the agent, the inventory or the environment. What changes from call to call travels as data in the client's
// environment: MGO_URI (the connection string), MGO_DB (the database), MGO_DOC (the command document as JSON) and
// MGO_READ, 1 for a read of data. The script connects, parses the document with EJSON.parse, runs it with runCommand,
// a read by the read preference that the driver read from the connection string (with its tags and its staleness),
// anything else with the read preference primary, named so that no preference of the string applies to it, closes a
// cursor the reply reports as open (with the id from the reply, by the same read preference), and prints the reply.
// Another server of the set may answer the killCursors, or none: then the cursor is not closed and the server closes it
// by itself, and the reply is still printed. An error of the command is one line on stderr and exit 1.
export const FIXED_SCRIPT = [
  'try {',
  '  const target = connect(process.env.MGO_URI).getSiblingDB(process.env.MGO_DB);',
  '  const read = { readPreference: process.env.MGO_READ === \'1\' ? target.getMongo().getReadPref() : \'primary\' };',
  '  const reply = target.runCommand(EJSON.parse(process.env.MGO_DOC), read);',
  '  const cursor = reply.cursor;',
  '  if (cursor && String(cursor.id) !== \'0\') {',
  '    let closed = false;',
  '    try {',
  '      const kill = target.runCommand({ killCursors: cursor.ns.slice(cursor.ns.indexOf(\'.\') + 1), cursors: [cursor.id] }, read);',
  '      closed = Array.isArray(kill.cursorsKilled) && kill.cursorsKilled.length > 0;',
  '    } catch {}',
  '    cursor.id = 0;',
  '    process.stderr.write(\'more results exist: only the first batch is shown\' + (closed ? \' and the cursor was closed\\n\' : \'; the server closes the cursor by itself\\n\'));',
  '  }',
  '  void process.stdout.write(EJSON.stringify(reply, null, 2) + \'\\n\');',
  '} catch (err) {',
  '  process.stderr.write(\'error: \' + String(err.codeName || err.name || \'Error\') + \': \' + String(err.message) + \'\\n\');',
  '  quit(1);',
  '}',
].join('\n');

// The arguments of every call: no connection at start, no banner, no rc file, and the fixed script.
export const CLIENT_ARGS = Object.freeze(['--nodb', '--quiet', '--norc', '--eval', FIXED_SCRIPT]);
