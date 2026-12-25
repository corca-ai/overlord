// Shared ResizeObserver and IntersectionObserver singletons for what moves in session rows.
// Avoids allocating N separate observer instances across all of them.

type ResizeCb = (width: number) => void;
type VisibleCb = (visible: boolean) => void;

const resizeMap = new WeakMap<Element, ResizeCb>();
const visibleMap = new WeakMap<Element, VisibleCb>();

let sharedRo: ResizeObserver | null = null;
let sharedIo: IntersectionObserver | null = null;

function getResizeObserver(): ResizeObserver | null {
  if (typeof ResizeObserver === 'undefined') return null;
  sharedRo ??= new ResizeObserver((entries) => {
    for (const entry of entries) resizeMap.get(entry.target)?.(entry.contentRect.width);
  });
  return sharedRo;
}

function getIntersectionObserver(): IntersectionObserver | null {
  if (typeof IntersectionObserver === 'undefined') return null;
  sharedIo ??= new IntersectionObserver((entries) => {
    for (const entry of entries) visibleMap.get(entry.target)?.(entry.isIntersecting);
  });
  return sharedIo;
}

export function observeVisible(el: Element, onVisible: VisibleCb): () => void {
  const io = getIntersectionObserver();
  visibleMap.set(el, onVisible);
  io?.observe(el);
  return () => {
    io?.unobserve(el);
    visibleMap.delete(el);
  };
}

export function observeTickerBox(el: Element, onResize: ResizeCb, onVisible: VisibleCb): () => void {
  const ro = getResizeObserver();
  const stop = observeVisible(el, onVisible);
  resizeMap.set(el, onResize);
  ro?.observe(el);
  return () => {
    stop();
    ro?.unobserve(el);
    resizeMap.delete(el);
  };
}
