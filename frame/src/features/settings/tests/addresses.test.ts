import { expect, test } from "vitest";
import * as addresses from "../lib/addresses";

// The address book as Settings edits it. Native refuses a book whose
// default or room choice names an identity that is gone, so every edit here
// must keep the book whole.

const ROOM = "01JFZ8Q2K3M4N5P6Q7R8S9T0V1";
const home: addresses.Identity = {
  id: "home",
  label: "Home",
  source: { kind: "typed", card: { city: "Lund", street: "Storgatan 1" } },
};
const mum: addresses.Identity = {
  id: "mum",
  label: "Mum",
  source: { kind: "contact", contact: "ABC:ABPerson" },
};
const me: addresses.Identity = { id: "me", label: "My card", source: { kind: "me" } };

test("an empty or unreadable setting reads as an empty book", () => {
  for (const stored of ["", "not json", "[]", '{"identities": 3}', "null"]) {
    expect(addresses.read(stored)).toEqual(addresses.empty());
  }
});

test("a book is written without empty parts and read back the same", () => {
  const book = addresses.setRoom(
    addresses.setDefault(addresses.add(addresses.add(addresses.empty(), home), mum), "home"),
    ROOM,
    "mum",
  );
  const text = addresses.write(book);
  expect(JSON.parse(text)).toEqual({
    identities: [home, mum],
    default: "home",
    rooms: { [ROOM]: "mum" },
  });
  expect(addresses.read(text)).toEqual(book);
  // A contact is kept as its identifier and label only.
  expect(JSON.parse(text).identities[1]).toEqual({
    id: "mum",
    label: "Mum",
    source: { kind: "contact", contact: "ABC:ABPerson" },
  });
});

test("removing an identity clears the default and room choices that named it", () => {
  let book = addresses.add(addresses.add(addresses.empty(), home), mum);
  book = addresses.setDefault(book, "mum");
  book = addresses.setRoom(book, ROOM, "mum");
  book = addresses.setRoom(book, "01JFZ8Q2K3M4N5P6Q7R8S9T0V2", addresses.NONE);
  const left = addresses.remove(book, "mum");
  expect(left.identities).toEqual([home]);
  expect(left.default).toBeUndefined();
  expect(left.rooms).toEqual({ "01JFZ8Q2K3M4N5P6Q7R8S9T0V2": "none" });
  expect(JSON.parse(addresses.write(addresses.remove(left, "home")))).toEqual({
    identities: [],
    rooms: { "01JFZ8Q2K3M4N5P6Q7R8S9T0V2": "none" },
  });
});

test("a default must name a held identity; an empty choice clears it", () => {
  const book = addresses.add(addresses.empty(), home);
  expect(addresses.setDefault(book, "gone").default).toBeUndefined();
  expect(addresses.setDefault(book, "home").default).toBe("home");
  expect(addresses.setDefault(addresses.setDefault(book, "home"), "").default).toBeUndefined();
  // A room that says nothing again leaves the map.
  expect(addresses.setRoom(addresses.setRoom(book, ROOM, "app"), ROOM, "").rooms).toEqual({});
});

test("typed text is trimmed, the street kept to three lines, empty parts dropped", () => {
  expect(
    addresses.trimmed({
      given: "  Ada ",
      family: "",
      street: " 1 Main St \n\n Flat 3 \n Line three\nLine four",
      city: "Port   land",
      phone: "x".repeat(300),
    }),
  ).toEqual({
    given: "Ada",
    street: "1 Main St\nFlat 3\nLine three",
    city: "Port land",
    phone: "x".repeat(addresses.MAX_TEXT),
  });
});

test("the book holds at most twenty identities", () => {
  let book = addresses.empty();
  for (let at = 0; at < addresses.MAX_IDENTITIES + 2; at += 1) {
    book = addresses.add(book, { ...me, id: `i${at}` });
  }
  expect(book.identities).toHaveLength(addresses.MAX_IDENTITIES);
  expect(addresses.full(book)).toBe(true);
});

test("Settings checks every contact the book links to, and the person's own card", () => {
  const book = addresses.add(addresses.add(addresses.add(addresses.empty(), home), mum), me);
  expect(addresses.contactRefs(book)).toEqual(["ABC:ABPerson", "me"]);
});

test("a country code names the country in English, which pages expect", () => {
  expect(addresses.countryName("SE")).toBe("Sweden");
  expect(addresses.countryName("")).toBe("");
  expect(addresses.COUNTRIES).toContain("US");
  expect(addresses.COUNTRIES.every((code) => /^[A-Z]{2}$/.test(code))).toBe(true);
});
