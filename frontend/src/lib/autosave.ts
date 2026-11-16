// Settings save by themselves: a change (a box ticked, a choice picked, a field left) waits a moment, then save runs once; a
// change made while it runs saves again after it. The returned function queues a save.
export function autosave(save: () => Promise<unknown>, wait = 400) {
  let timer: ReturnType<typeof setTimeout> | undefined, running = false, again = false;
  const run = async () => {
    if (running) { again = true; return; }
    running = true;
    try { await save(); } finally { running = false; if (again) { again = false; void run(); } }
  };
  return () => { clearTimeout(timer); timer = setTimeout(run, wait); };
}
