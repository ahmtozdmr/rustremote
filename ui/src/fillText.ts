// The values and the plural of a translated text. Also run by `npm --prefix ui test`.

const plurals = new Map<string, Intl.PluralRules>();

function isOne(lang: string, n: unknown): boolean {
  let rules = plurals.get(lang);
  if (!rules) plurals.set(lang, (rules = new Intl.PluralRules(lang)));
  return rules.select(Number(n)) === "one";
}

/** Fills `{name}` and `{name|one|more}` in a text of language `lang`. */
export function fill(text: string, vars: Record<string, string | number>, lang: string): string {
  return text.replace(/\{(\w+)(?:\|([^{}|]*)\|([^{}|]*))?\}/g, (whole, name: string, one?: string, more?: string) => {
    if (!(name in vars)) return whole;
    return one === undefined || more === undefined ? String(vars[name]) : isOne(lang, vars[name]) ? one : more;
  });
}
