export const LANGS: string[];
export function sentences(): { found: Map<string, { file: string; line: number; plural: boolean }[]>; bad: string[] };
export function check(): { problems: string[]; keys: string[]; report: Record<string, { missing: string[]; unused: string[]; wrong: string[] }> };
