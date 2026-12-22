// The address book as the "addresses.book" setting stores it, and the edits
// Settings makes to it. Mirrors ro_core::addresses: native checks every write
// and refuses a book that breaks a bound, so each edit here keeps the book
// whole (no default or room choice naming an identity that is gone).

export type Card = {
  given?: string;
  family?: string;
  additional?: string;
  street?: string;
  city?: string;
  region?: string;
  postal_code?: string;
  country?: string;
  country_code?: string;
  email?: string;
  phone?: string;
};

type Source = { kind: "typed"; card: Card } | { kind: "me" } | { kind: "contact"; contact: string };

export type Identity = { id: string; label: string; source: Source };

/** "app" (the app default, chosen by hand), "none", or an identity's id. */
export type RoomChoice = string;

export type Book = {
  identities: Identity[];
  default?: string;
  rooms?: Record<string, RoomChoice>;
};

export const BOOK_KEY = "addresses.book";
export const OFFER_KEY = "addresses.offer";
export const MAX_IDENTITIES = 20;
export const MAX_TEXT = 256;
export const MAX_LABEL = 64;
export const APP = "app";
export const NONE = "none";

export const empty = (): Book => ({ identities: [] });

/** The stored book, or an empty one when there is none or it cannot be read. */
export function read(stored: string): Book {
  if (!stored) return empty();
  try {
    const book = JSON.parse(stored) as Partial<Book>;
    if (!book || typeof book !== "object" || !Array.isArray(book.identities)) return empty();
    return {
      identities: book.identities,
      ...(book.default ? { default: book.default } : {}),
      ...(book.rooms && typeof book.rooms === "object" ? { rooms: { ...book.rooms } } : {}),
    };
  } catch {
    return empty();
  }
}

/** The setting's text: empty parts and an empty room map are left out. */
export function write(book: Book): string {
  const rooms = book.rooms && Object.keys(book.rooms).length > 0 ? { rooms: book.rooms } : {};
  return JSON.stringify({
    identities: book.identities.map((identity) =>
      identity.source.kind === "typed"
        ? { ...identity, source: { kind: "typed", card: trimmed(identity.source.card) } }
        : identity,
    ),
    ...(book.default ? { default: book.default } : {}),
    ...rooms,
  });
}

/** Each part trimmed, the street's lines too; empty parts dropped. */
export function trimmed(card: Card): Card {
  const out: Card = {};
  for (const [key, value] of Object.entries(card) as [keyof Card, string | undefined][]) {
    const text =
      key === "street"
        ? (value ?? "")
            .split("\n")
            .map((line) => line.trim())
            .filter(Boolean)
            .slice(0, 3)
            .join("\n")
        : (value ?? "").replace(/\s+/g, " ").trim();
    if (text) out[key] = text.slice(0, MAX_TEXT);
  }
  return out;
}

export const full = (book: Book) => book.identities.length >= MAX_IDENTITIES;

/** A new identity's id: letters, digits and hyphens. */
export const newId = () => crypto.randomUUID();

/** Adds an identity at the end; the book unchanged when it is full. */
export function add(book: Book, identity: Identity): Book {
  if (full(book)) return book;
  return { ...book, identities: [...book.identities, identity] };
}

/** Replaces the identity with the same id. */
export function replace(book: Book, identity: Identity): Book {
  return {
    ...book,
    identities: book.identities.map((held) => (held.id === identity.id ? identity : held)),
  };
}

/** Removes an identity, and the default and room choices that named it. */
export function remove(book: Book, id: string): Book {
  const rooms = Object.fromEntries(
    Object.entries(book.rooms ?? {}).filter(([, choice]) => choice !== id),
  );
  return {
    identities: book.identities.filter((identity) => identity.id !== id),
    ...(book.default && book.default !== id ? { default: book.default } : {}),
    ...(Object.keys(rooms).length > 0 ? { rooms } : {}),
  };
}

/** Sets the app default; "" for none. */
export function setDefault(book: Book, id: string): Book {
  const rest: Book = { ...book };
  delete rest.default;
  return id && book.identities.some((identity) => identity.id === id)
    ? { ...rest, default: id }
    : rest;
}

/** A room's choice; "" says nothing (the room follows the app). */
export function setRoom(book: Book, room: string, choice: RoomChoice): Book {
  const rooms = { ...(book.rooms ?? {}) };
  if (choice) rooms[room] = choice;
  else delete rooms[room];
  return { ...book, rooms };
}

/** The contact identifiers Settings checks are still there; "me" for the
 *  person's own card. */
export function contactRefs(book: Book): string[] {
  return book.identities.flatMap((identity) =>
    identity.source.kind === "me"
      ? ["me"]
      : identity.source.kind === "contact"
        ? [identity.source.contact]
        : [],
  );
}

/** ISO 3166-1 two-letter codes Settings offers for a typed address. */
export const COUNTRIES = (
  "AD AE AF AG AI AL AM AO AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR " +
  "BS BT BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ " +
  "EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GT GU GW " +
  "GY HK HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY " +
  "KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU " +
  "MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT " +
  "PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC " +
  "TD TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS YE " +
  "YT ZA ZM ZW"
).split(" ");

/** A country's name in English, which a page most often expects. */
export function countryName(code: string): string {
  if (!code) return "";
  try {
    return new Intl.DisplayNames(["en"], { type: "region" }).of(code) ?? "";
  } catch {
    return "";
  }
}
