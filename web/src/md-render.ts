// Lazy-loaded renderers for Markdown Mermaid diagrams (Pele) and TeX math (MathJax).
// Both libraries are imported on demand so the main dashboard bundle stays small.

interface MathRenderer {
  texToSvg: (tex: string, display: boolean) => string;
}

let mathPromise: Promise<MathRenderer> | null = null;

async function createMathRenderer(): Promise<MathRenderer> {
  const [{ mathjax }, { TeX }, { SVG }, { liteAdaptor }, { RegisterHTMLHandler }, { AllPackages }] = await Promise.all([
    import('mathjax-full/js/mathjax.js'),
    import('mathjax-full/js/input/tex.js'),
    import('mathjax-full/js/output/svg.js'),
    import('mathjax-full/js/adaptors/liteAdaptor.js'),
    import('mathjax-full/js/handlers/html.js'),
    import('mathjax-full/js/input/tex/AllPackages.js'),
  ]);
  const adaptor = liteAdaptor();
  RegisterHTMLHandler(adaptor);
  const safePackages = AllPackages.filter((p) => p !== 'html' && p !== 'require' && p !== 'action');
  const doc = mathjax.document('', {
    // One document serves every formula, and the same one is drawn anew each time it is opened.
    InputJax: new TeX({ packages: safePackages, ignoreDuplicateLabels: true }),
    OutputJax: new SVG({ fontCache: 'none' }),
  });
  return {
    texToSvg(tex: string, display: boolean): string {
      const node = doc.convert(tex, { display, em: 14, ex: 7, containerWidth: 80 * 14 }) as Parameters<
        typeof adaptor.innerHTML
      >[0];
      return adaptor.innerHTML(node);
    },
  };
}

async function loadMathRenderer(): Promise<MathRenderer> {
  mathPromise ??= createMathRenderer().catch((e: unknown) => {
    mathPromise = null;
    throw e;
  });
  return mathPromise;
}

function sanitizeSvg(root: Element): void {
  for (const el of root.querySelectorAll('script, foreignObject')) el.remove();
  for (const el of [root, ...root.querySelectorAll('*')]) {
    for (const attr of Array.from(el.attributes)) {
      const name = attr.name.toLowerCase();
      const val = attr.value.trim();
      if (name.startsWith('on') || ((name === 'href' || name === 'xlink:href') && !val.startsWith('#'))) {
        el.removeAttribute(attr.name);
      }
    }
  }
}

let turn: Promise<void> = Promise.resolve();
let busySince = 0;
/** Lets the page answer between formulas once they have taken this long. */
const SLICE_MS = 12;
const breathe = async (): Promise<void> => {
  if (performance.now() - busySince < SLICE_MS) return;
  await new Promise((resolve) => setTimeout(resolve, 0));
  busySince = performance.now();
};

export async function renderMathSvg(tex: string, display: boolean): Promise<string> {
  const renderer = await loadMathRenderer();
  await (turn = turn.then(breathe));
  return renderer.texToSvg(tex, display);
}

export function mountSvgElement(container: HTMLElement, svgMarkup: string): boolean {
  const parsed = new DOMParser().parseFromString(svgMarkup, 'image/svg+xml');
  const root = parsed.documentElement;
  if (!root || root.tagName.toLowerCase() !== 'svg' || parsed.querySelector('parsererror')) return false;
  sanitizeSvg(root);
  container.replaceChildren(document.importNode(root, true));
  return true;
}

export async function mountMermaidDiagram(container: HTMLElement, source: string): Promise<() => void> {
  const { mount } = await import('pele');
  const mounted = mount(container, source);
  return () => {
    mounted.destroy();
  };
}
