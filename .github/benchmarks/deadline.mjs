// The after-search deadline: a search the model ran gets its answer, or none with a recorded
// reason, from a hook process that ends within this time. Hosts stop a hook at their own
// timeout (`hookTimeout` in hosts/hooks.json); Craft's own deadline is far below every timeout
// Craft sets, and applies where the host's default decides.
import { HOSTS } from '../../hosts/registry.mjs';

export const AFTER_SEARCH_DEADLINE_MS = 1000;
// A search where Project Intelligence has no index to read (disabled, or a folder outside the project)
// costs what a hook with nothing to do costs: its median exceeds the matched no-op's by at most this.
export const NOOP_TOLERANCE_MS = 25;

// The deadline on `host`: Craft's own, or the host's timeout where that is shorter.
export function deadlineFor(host, hosts = HOSTS) {
  const seconds = hosts[host]?.hookTimeout?.seconds;
  return Number.isFinite(seconds) ? Math.min(seconds * 1000, AFTER_SEARCH_DEADLINE_MS) : AFTER_SEARCH_DEADLINE_MS;
}

// Each host that runs hooks, with its deadline and where its timeout comes from.
export function deadlines(hosts = HOSTS) {
  return Object.fromEntries(Object.entries(hosts).filter(([, host]) => host.hookTimeout)
    .map(([name, host]) => [name, { deadlineMs: deadlineFor(name, hosts), hostTimeoutSeconds: host.hookTimeout.seconds, setBy: host.hookTimeout.setBy }]));
}

// One failure per run of cell `name` slower than `deadlineMs`, from per-run wall times in seconds.
export function overDeadline(name, times, deadlineMs) {
  return times.flatMap((seconds, run) => !(seconds * 1000 <= deadlineMs)
    ? [`${name}: run ${run + 1} took ${Math.round(seconds * 1000)} ms, over the ${deadlineMs} ms deadline`] : []);
}

// The failure when `name`'s median exceeds the matched no-op's by more than the tolerance, or null.
export function overNoop(name, times, noopTimes, tolerance = NOOP_TOLERANCE_MS) {
  const median = list => {
    const sorted = list.toSorted((a, b) => a - b);
    return (sorted[Math.floor((sorted.length - 1) / 2)] + sorted[Math.floor(sorted.length / 2)]) / 2 * 1000;
  };
  const extra = median(times) - median(noopTimes);
  return extra > tolerance ? `${name}: median ${Math.round(extra)} ms above the matched no-op, over the ${tolerance} ms tolerance` : null;
}
