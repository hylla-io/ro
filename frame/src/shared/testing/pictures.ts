const svg = (width: number, height: number, body: string) =>
  `data:image/svg+xml,${encodeURIComponent(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">${body}</svg>`,
  )}`;

/** A wide photo with a figure off centre, standing in for a picked picture in looks. */
export const landscapeFixture = svg(
  1600,
  900,
  `<defs><linearGradient id="s" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#9cc3e6"/><stop offset="1" stop-color="#f3d9b9"/></linearGradient></defs>
  <rect width="1600" height="900" fill="url(#s)"/>
  <path d="M0 640q300-120 620-40t560-20 420 60v260H0z" fill="#6f8f6a"/>
  <path d="M0 760q420-90 820-10t780-20v170H0z" fill="#4e6b4c"/>
  <circle cx="1040" cy="420" r="92" fill="#3b2a35"/>
  <path d="M860 900c14-170 90-260 180-260s166 90 180 260z" fill="#3b2a35"/>`,
);
