// The answers pages read last, kept by what was asked for: a page opened again (Back, most of all) or a folder gone back to
// shows them at once, while it is asked for again. They are one person's in one company: whoever signs in next on this tab
// starts with none of them.
const answers = new Map<string, unknown>();
let whose = '';
export function heldFor(store: { company: { id: string }; user: { id: string } | null }) {
 const who = `${store.company.id}/${store.user?.id ?? ''}`;
 if (who !== whose) { whose = who; answers.clear(); }
 return {
  get: <T>(key: string) => answers.get(key) as T | undefined,
  set(key: string, value: unknown) { answers.delete(key); answers.set(key, value); if (answers.size > 60) answers.delete(answers.keys().next().value!); },
 };
}
