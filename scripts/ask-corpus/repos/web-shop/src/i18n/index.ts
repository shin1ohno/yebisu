import en from "./en.json";
import ja from "./ja.json";

type Key = keyof typeof ja;
const table = navigator.language.startsWith("ja") ? ja : en;

export function t(key: Key): string {
  return table[key] ?? key;
}
