// Inlines base.css and engine.js into each artboard: node design/osdy-office/src/build.mjs
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
const dir = new URL('./', import.meta.url), css = readFileSync(new URL('base.css', dir), 'utf8'), js = readFileSync(new URL('engine.js', dir), 'utf8');
for (const f of readdirSync(dir).filter(f => f.endsWith('.html')))
  writeFileSync(new URL('../' + f, dir), readFileSync(new URL(f, dir), 'utf8').replace('/*BASE*/', () => css).replace('/*ENGINE*/', () => js));
