/**
 * ro's own pages on the web, shown under About. ro has no website, help,
 * forum or social pages of its own yet, so the list is empty and About shows
 * no links; the pages of the app it is based on are not offered.
 */
export const links: readonly {
  id: "website" | "docs" | "github" | "discord" | "youtube";
  url: string;
  label: () => string;
}[] = [];
