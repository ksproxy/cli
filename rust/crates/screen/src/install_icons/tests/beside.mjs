// installIcons of the Node version, for the worlds of beside.rs: the variables are those of this process, the platform
// and the umask are its arguments.
import { installIcons } from '../../../../../../src/start/screen/install-icons.js';

const [platform, umask] = process.argv.slice(2);
process.umask(Number(umask));
process.stdout.write(`ANSWER:${JSON.stringify(installIcons({ env: process.env, platform }))}\n`);
