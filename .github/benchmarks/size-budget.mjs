// The release executable's size per target in bytes, as the native job builds it with the pinned
// toolchain. A pull request whose executable exceeds its target's line by more than the tolerance
// fails the job's benchmark checks; the change that needs the room raises the line here.
export const TOLERANCE = 0.02;
export const BUDGET = {
  'aarch64-apple-darwin': 28_902_496,
  'aarch64-unknown-linux-gnu': 29_602_160,
  'x86_64-pc-windows-msvc': 30_053_888,
  'x86_64-unknown-linux-gnu': 31_496_688
};
// The same for `craft-artifacts`, which only the craft-artifacts package ships.
export const ARTIFACTS_BUDGET = {
  'aarch64-apple-darwin': 1_859_040,
  'aarch64-unknown-linux-gnu': 1_971_744,
  'x86_64-pc-windows-msvc': 2_314_240,
  'x86_64-unknown-linux-gnu': 2_485_288
};

// The failure to report for an executable of `bytes` on `target`, or null within the budget.
export function sizeFailure(target, bytes, budget = BUDGET, tolerance = TOLERANCE, check = 'install/native-binary') {
  const limit = budget[target];
  if (!Number.isSafeInteger(limit)) return `${check}: no size budget for ${target}`;
  if (!Number.isSafeInteger(bytes) || bytes > Math.floor(limit * (1 + tolerance))) {
    return `${check}: ${bytes} bytes exceed the ${target} budget of ${limit} bytes by more than ${tolerance * 100}%; `
      + 'raise its line in .github/benchmarks/size-budget.mjs in the change that needs the room';
  }
  return null;
}
