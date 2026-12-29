// What was pressed grows into what it opens, and that shrinks back into it, by a view transition.
// app.css says how it looks.
import { tick } from 'svelte';
import { prefersReducedMotion } from './dom-guards';

type Found = HTMLElement | null | undefined;
const ignore = (): void => {};

/** Makes `change`, and lets `from` turn into what `into` finds after it, or fade if that is nothing.
 *  Where that cannot be shown, the change is made at once. */
function morph(name: string, from: Found, into: () => Found, change: () => void): void {
  if (!from?.isConnected || !('startViewTransition' in document) || prefersReducedMotion()) {
    change();
    return;
  }
  let to: Found = null;
  from.style.viewTransitionName = name;
  const transition = document.startViewTransition(async () => {
    // Only one element may have the name at a time.
    from.style.viewTransitionName = '';
    change();
    await tick();
    to = into();
    if (to) to.style.viewTransitionName = name;
  });
  // One that is skipped, by the next one or in a hidden page, has made its change all the same.
  transition.ready.catch(ignore);
  void transition.finished.catch(ignore).then(() => {
    if (to?.style.viewTransitionName === name) to.style.viewTransitionName = '';
  });
}

const panelIn = (page: Found): Found => page?.querySelector<HTMLElement>('.file-preview');

/** The chip of a file, if it is in sight in its row. `path` may start at the root of a repository,
 *  and the host may know the file by a longer path than the agent does. */
function chipOf(page: Found, path: string): Found {
  const chips = [...(page?.querySelectorAll<HTMLElement>('.recent-link-chip') ?? [])];
  const chip =
    path &&
    chips.find(
      ({ title }) => title === path || title.endsWith('/' + path) || (title.startsWith('/') && path.endsWith(title)),
    );
  const row = chip && chip.parentElement?.getBoundingClientRect();
  if (!chip || !row) return null;
  const { left, right } = chip.getBoundingClientRect();
  return right > row.left && left < row.right ? chip : null;
}

export function growFile(page: Found, chip: Found, change: () => void): void {
  morph('opened-file', chip, () => panelIn(page), change);
}

/** Behind a file may be the list it was picked from, which then stays. */
export function shrinkFile(page: Found, path: string, change: () => void): void {
  morph('closed-file', panelIn(page), () => (panelIn(page) ? null : chipOf(page, path)), change);
}
