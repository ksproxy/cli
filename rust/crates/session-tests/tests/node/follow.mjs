// Follows the log file as `ksproxy start` of Node does, and prints each entry that it sees, until stdin ends.
import { startFollower } from '../../../../../src/log/log-follow.js';

const follower = startFollower(process.argv[2], (entry) => process.stdout.write(`${JSON.stringify(entry)}\n`), 0, 20);
process.stdout.write('"ready"\n');
process.stdin.resume();
process.stdin.on('end', () => follower.stop());
