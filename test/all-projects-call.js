import { allProjects } from '../src/inventory/all-projects.js';

// allProjects with the call that handleMessage asks of a backend: projectOfCall, and its run at once. serveAll of
// src/server/mcp-all.js has one of its own, in which a call first waits for its turn.
export function backendOf(env) {
  const all = allProjects(env);
  return {
    ...all,
    async call(name, args, options) {
      const { answer, list, run = list } = all.projectOfCall(name, args);
      return answer ?? run(options);
    },
  };
}
