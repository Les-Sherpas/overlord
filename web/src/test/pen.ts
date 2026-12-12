/** A 2D canvas context that remembers what was painted, in what colour and at what alpha. */
export type Painted = { readonly fn: string; readonly style: unknown; readonly alpha: number };
export type Fill = Painted & { readonly x: number; readonly y: number; readonly w: number };

export class Pen {
  fillStyle: unknown = "";
  strokeStyle: unknown = "";
  globalAlpha = 1;
  lineWidth = 1;
  readonly rects: Fill[] = [];
  readonly rounded: Fill[] = [];
  readonly shapes: Painted[] = [];
  readonly cleared: number[][] = [];
  readonly transforms: number[][] = [];
  readonly translations: number[][] = [];
  private pending: Fill | null = null;

  setTransform(...matrix: number[]) {
    this.transforms.push(matrix);
  }
  clearRect(...area: number[]) {
    this.cleared.push(area);
  }
  fillRect(x: number, y: number, w: number) {
    this.rects.push({ alpha: this.globalAlpha, fn: "fillRect", style: this.fillStyle, w, x, y });
  }
  beginPath() {}
  roundRect(x: number, y: number, w: number) {
    this.pending = { alpha: this.globalAlpha, fn: "roundRect", style: this.fillStyle, w, x, y };
  }
  fill(shape?: unknown) {
    if (shape === undefined && this.pending !== null) {
      this.rounded.push(this.pending);
    } else {
      this.shapes.push({ alpha: this.globalAlpha, fn: "fill", style: this.fillStyle });
    }
  }
  stroke() {
    this.shapes.push({ alpha: this.globalAlpha, fn: "stroke", style: this.strokeStyle });
  }
  save() {}
  restore() {}
  translate(...by: number[]) {
    this.translations.push(by);
  }
}
