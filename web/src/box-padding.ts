/** The padding of an element, read again only when its size has changed. */
export class BoxPadding {
  left = 0;
  right = 0;
  top = 0;
  bottom = 0;
  private readonly box: HTMLElement;
  private width = -1;
  private height = -1;

  constructor(box: HTMLElement) {
    this.box = box;
  }

  forget(): void {
    this.width = -1;
  }

  read(): this {
    const { box } = this;
    if (this.width === box.clientWidth && this.height === box.clientHeight) return this;
    const css = getComputedStyle(box);
    this.left = parseFloat(css.paddingLeft) || 0;
    this.right = parseFloat(css.paddingRight) || 0;
    this.top = parseFloat(css.paddingTop) || 0;
    this.bottom = parseFloat(css.paddingBottom) || 0;
    this.width = box.clientWidth;
    this.height = box.clientHeight;
    return this;
  }
}
