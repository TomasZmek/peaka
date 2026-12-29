import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { readFileSync } from 'node:fs';
import { po as poParser } from 'gettext-parser';
import type { Plugin } from 'vite';

/** Klíč seznamu šablon zpráv ze serveru v katalogu (stejný v src/lib/i18n.svelte.ts). */
const TEMPLATES = '\u0001templates';

/** Překlady (#216): `import … from '…/cs.po'` dá JSON { text nebo ctx\u0004text: překlad | tvary plurálu }. */
function po(): Plugin {
  return {
    name: 'peaka-po',
    load(id) {
      if (!id.endsWith('.po')) return null;
      this.addWatchFile(id);
      const parsed = poParser.parse(readFileSync(id));
      const out: Record<string, string | string[]> = {};
      const templates: string[] = [];
      for (const [ctx, msgs] of Object.entries(parsed.translations)) {
        for (const [msgid, m] of Object.entries(msgs)) {
          if (!msgid) continue;
          const strs = m.msgstr ?? [];
          if (!strs.some(Boolean)) continue;
          out[ctx ? `${ctx}\u0004${msgid}` : msgid] = m.msgid_plural ? strs : strs[0];
          // šablony zpráv ze serveru (trf!, #220): web podle nich překládá hotové české zprávy
          if (!ctx && !m.msgid_plural && msgid.includes('{') && /(^|\n)(crates|modules)\//.test(m.comments?.reference ?? '')) templates.push(msgid);
        }
      }
      out[TEMPLATES] = templates;
      return `export default ${JSON.stringify(out)};`;
    },
  };
}

// Aplikace běží pod /app; při vývoji (`npm run dev`) jde API a přihlášení na běžící Peaka.
const backend = process.env.PEAKA_URL ?? process.env.RUNLAB_URL ?? 'http://127.0.0.1:8080';
const proxied = ['/api', '/login', '/odhlasit', '/sync', '/m', '/aktivity', '/activities', '/kalendar', '/plan', '/zavody', '/moduly', '/joby', '/ucet', '/uzivatele', '/tokeny', '/audit'];

export default defineConfig({
  base: '/app/',
  plugins: [po(), svelte()],
  server: { proxy: Object.fromEntries(proxied.map((p) => [p, backend])) },
  build: { outDir: 'dist', emptyOutDir: true, sourcemap: false },
});
