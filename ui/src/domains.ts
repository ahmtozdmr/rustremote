import type { DomainCredential, NodeDetail } from "./api";

/** Domain names typed with commas, semicolons or spaces between them. */
export function parseDomainNames(text: string): string[] {
  return text.split(/[\s,;]+/).filter(Boolean);
}

/** Entries whose names or user contain `query`, sorted by the first name. */
export function filterDomains(list: DomainCredential[], query: string): DomainCredential[] {
  const wanted = query.trim().toLocaleLowerCase("en");
  return list
    .filter((e) => [...e.names, e.username].some((text) => text.toLocaleLowerCase("en").includes(wanted)))
    .sort((a, b) => a.names[0].localeCompare(b.names[0]));
}

/** `DOMAIN\user`, `user@domain` or just the user. */
export function loginName(login: NonNullable<NodeDetail["login"]>): string {
  const user = login.username ?? "";
  if (!login.domain || !user || /[\\@]/.test(user)) return user;
  return `${login.domain}\\${user}`;
}
