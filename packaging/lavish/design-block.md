# Overlord's look for lavish artifacts

This supersedes lavish's design guidance below wherever they disagree. The artifact opens inside Overlord, so design it from Overlord's DESIGN.md.

1. Put `data-theme="overlord"` on `<html>` and keep lavish's CDN snippet (the Tailwind browser runtime and daisyUI) exactly as `overlord lavish design` gives it below. Never switch daisyUI themes: Overlord injects its own `overlord` theme, light and dark, following the app.
2. Colours: only daisyUI semantic classes (`bg-base-100`, `text-base-content`, `btn-primary`, `badge-success`, …) or `var(--color-…)` daisyUI variables. No hex, `rgb()`, `hsl()` or named colours, no gradients.
3. Type: no `<link>` or `@import` of fonts, no `font-family`: the theme sets Geist and Geist Mono. Sizes are Tailwind's `text-xs` to `text-2xl` only.
4. Spacing on Tailwind's 4px scale (`p-4`, `gap-3`). Corners from the theme (`rounded-box`, `rounded-field`).
5. No emoji.
6. No whiteboard opt-in (`data-lavish-whiteboard`, a `.mermaid` container): Overlord's viewer does not serve it. Draw diagrams as inline SVG.

## Recipes

Each uses only the rules above.

### Comparison cards

```html
<div class="grid gap-4 md:grid-cols-3">
  <div class="card card-border bg-base-100">
    <div class="card-body">
      <h2 class="card-title">Option A</h2>
      <span class="badge badge-soft badge-success">Recommended</span>
      <p class="text-sm text-base-content/70">What it is, and what it costs, in one sentence.</p>
    </div>
  </div>
  <div class="card card-border bg-base-100">
    <div class="card-body">
      <h2 class="card-title">Option B</h2>
      <span class="badge badge-soft badge-warning">Riskier</span>
      <p class="text-sm text-base-content/70">What it is, and what it costs, in one sentence.</p>
    </div>
  </div>
</div>
```

### Table

```html
<div class="overflow-x-auto rounded-box border border-base-content/10 bg-base-100">
  <table class="table table-zebra">
    <thead><tr><th>Name</th><th>State</th><th>Owner</th></tr></thead>
    <tbody>
      <tr><td>Billing page</td><td><span class="badge badge-soft badge-success">Done</span></td><td>Ann</td></tr>
      <tr><td>Invoice export</td><td><span class="badge badge-soft badge-warning">Open</span></td><td>Bob</td></tr>
    </tbody>
  </table>
</div>
```

### Option form

```html
<form data-lavish-question="plan" class="flex flex-col gap-3"
  onsubmit="event.preventDefault(); const choice = new FormData(event.currentTarget).get('plan'); if (choice) window.lavish.queuePrompt('Use the ' + choice + ' plan', { tag: 'choice', text: 'Plan: ' + choice, element: event.currentTarget, data: { question: 'plan', answer: choice } });">
  <label class="label cursor-pointer justify-start gap-3"><input type="radio" name="plan" value="Starter" class="radio radio-primary"> Starter</label>
  <label class="label cursor-pointer justify-start gap-3"><input type="radio" name="plan" value="Pro" class="radio radio-primary"> Pro</label>
  <button type="submit" class="btn btn-primary w-fit">Queue this answer</button>
</form>
```

### Diagram

Mermaid stays out: hand-author inline SVG, its colours from daisyUI variables.

```html
<svg viewBox="0 0 320 80" class="w-full max-w-md" role="img" aria-label="Request flow: client, API, database">
  <rect x="4" y="20" width="80" height="40" style="fill: var(--color-base-200); stroke: var(--color-base-content)"/>
  <text x="44" y="45" text-anchor="middle" class="text-xs" style="fill: var(--color-base-content)">Client</text>
  <path d="M84 40h36" style="stroke: var(--color-base-content)"/>
  <rect x="120" y="20" width="80" height="40" style="fill: var(--color-base-200); stroke: var(--color-base-content)"/>
  <text x="160" y="45" text-anchor="middle" class="text-xs" style="fill: var(--color-base-content)">API</text>
  <path d="M200 40h36" style="stroke: var(--color-base-content)"/>
  <rect x="236" y="20" width="80" height="40" style="fill: var(--color-base-200); stroke: var(--color-base-content)"/>
  <text x="276" y="45" text-anchor="middle" class="text-xs" style="fill: var(--color-base-content)">Database</text>
</svg>
```

### Code block

```html
<div class="mockup-code w-full overflow-x-auto">
  <pre data-prefix="1"><code>const total = items.reduce((sum, item) =&gt; sum + item.price, 0);</code></pre>
  <pre data-prefix="2"><code>console.log(total);</code></pre>
</div>
```

## Keep lavish's functional rules

- A choice the reader makes is a form: read `overlord lavish playbook input` first, then use `data-lavish-question` on the form and send the final answer once with `window.lavish.queuePrompt`, never one prompt per click.
- No horizontal overflow at 390 px: grid and flex children get `min-w-0`, tables sit in `overflow-x-auto`.

## Publish

Publish with `overlord lavish <file>`; feedback arrives in your chat.
