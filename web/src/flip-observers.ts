// Shared ResizeObserver and IntersectionObserver singletons for FlipLine tickers.
// Avoids allocating N separate observer instances across all session rows.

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

export function observeTickerBox(el: Element, onResize: ResizeCb, onVisible: VisibleCb): () => void {
  const ro = getResizeObserver();
  const io = getIntersectionObserver();
  resizeMap.set(el, onResize);
  visibleMap.set(el, onVisible);
  ro?.observe(el);
  io?.observe(el);
  return () => {
    ro?.unobserve(el);
    io?.unobserve(el);
    resizeMap.delete(el);
    visibleMap.delete(el);
  };
}
