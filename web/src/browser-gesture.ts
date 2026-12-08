// Keep Safari's interactive Back/Forward gesture available at both viewport edges.
export function historyEdge(node: HTMLElement, event: Pick<PointerEvent, 'pointerType' | 'clientX'>): boolean {
  const width = node.ownerDocument?.defaultView?.innerWidth ?? Infinity;
  return event.pointerType === 'touch' && (event.clientX < 28 || event.clientX > width - 28);
}
