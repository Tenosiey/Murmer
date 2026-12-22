/**
 * Guards the design tokens components refer to.
 *
 * A `var(--token)` nobody defines is not an error anywhere: the browser drops
 * the declaration, so an error message loses its red or a panel its border
 * and neither the build nor `svelte-check` says a word.
 */
import { describe, expect, it } from 'vitest';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const src = fileURLToPath(new URL('../src', import.meta.url));
const files = readdirSync(src, { recursive: true, encoding: 'utf8' })
  .filter((file) => /\.(svelte|ts|css|html)$/.test(file))
  .map((file) => ({ file, text: readFileSync(join(src, file), 'utf8') }));

describe('design tokens', () => {
  it('are all defined somewhere', () => {
    // `--token:` covers stylesheets, inline styles and `style:` directives;
    // the quoted form covers `style.setProperty('--token', …)`.
    const defined = new Set(
      files.flatMap(({ text }) =>
        [...text.matchAll(/(--[a-z][\w-]*)(?=\s*:|=|['"]\s*,)/g)].map((match) => match[1])
      )
    );
    expect(defined).toContain('--color-surface');

    // Only uses without a fallback: with one, a missing token is a choice.
    const missing = files.flatMap(({ file, text }) =>
      [...text.matchAll(/var\(\s*(--[a-z][\w-]*)\s*\)/g)]
        .filter((match) => !defined.has(match[1]))
        .map((match) => `${file}: ${match[1]}`)
    );
    expect(missing).toEqual([]);
  });
});
