// Node's `v8`, the one part that means something here: nerv never builds a startup
// snapshot. Heap statistics and serialization are V8's own and are not copied.
export const startupSnapshot = {
  // Node 26 answers 0, not false; code only tests it, so the same falsy value is given.
  isBuildingSnapshot: () => 0,
}

export default { startupSnapshot }
