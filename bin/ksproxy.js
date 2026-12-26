#!/usr/bin/env -S node --disable-sigusr1
process.on('SIGUSR1', () => {});
const { runEntry } = await import('../src/cli/entry.js');

await runEntry(process);
