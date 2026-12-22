#!/usr/bin/env -S node --disable-sigusr1
process.on('SIGUSR1', () => {});
const { runEntry } = await import('../src/entry.js');

await runEntry(process);
