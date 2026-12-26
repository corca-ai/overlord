/** Repeats a key that is held down, but leaves a turn out while the key before is on its way
 * (`press` returns when it has arrived): over a slow connection the keys would pile up, and go
 * on after the finger is gone. */
export function repeater(): (press: () => unknown) => void {
  let underWay = false;
  return (press) => {
    if (underWay) return;
    underWay = true;
    void Promise.resolve(press()).finally(() => {
      underWay = false;
    });
  };
}
