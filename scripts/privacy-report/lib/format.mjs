// Small pure helpers shared by the report and the page generator.

const MONTHS = [
  'January', 'February', 'March', 'April', 'May', 'June',
  'July', 'August', 'September', 'October', 'November', 'December',
];

/** "2026-12-21" -> "21 December 2026". */
export function longDate(day) {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(day));
  if (!match) throw new Error(`not a date: ${day}`);
  return `${Number(match[3])} ${MONTHS[Number(match[2]) - 1]} ${match[1]}`;
}

/** The local calendar day of a Date, as "YYYY-MM-DD". */
export function localDay(date) {
  const pad = (n) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

/** Whole days from day a to day b ("YYYY-MM-DD" each). */
export function daysBetween(a, b) {
  const ms = (day) => Date.parse(`${day}T00:00:00Z`);
  return Math.round((ms(b) - ms(a)) / 86_400_000);
}

export function thousands(n) {
  return String(Math.round(n)).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
}

/** EFF prints bits with at least one decimal: 1.0, 0.94, 17.27. */
export function bitsText(n) {
  return Number.isInteger(n) ? n.toFixed(1) : String(n);
}

/** "One in x": as EFF prints it below 1000 (2.0, 57.96), else a whole number with commas. */
export function oneInText(n) {
  return n >= 1000 ? thousands(n) : bitsText(n);
}

export function escapeHtml(text) {
  return String(text)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}
