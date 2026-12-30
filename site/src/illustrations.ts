// Small pixel motifs use the same hard edges as the landscape and Goo.
const motifs = {
  chip: `<path fill="#536daf" d="M6 1h2v22H6zm5 0h2v22h-2zm5 0h2v22h-2zM1 6h22v2H1zm0 5h22v2H1zm0 5h22v2H1z"/>
    <path fill="#145292" d="M4 4h16v16H4z"/><path fill="#188bd1" d="M5 5h14v13H5z"/>
    <path fill="#0e527e" d="M7 7h10v10H7z"/><path fill="#61e1ed" d="M8 8h3v3H8zm5 0h3v3h-3zm-5 5h3v3H8zm5 0h3v3h-3z"/>
    <path fill="#b4faff" d="M5 5h14v1H5zM5 6h1v7H5z"/>`,
  dispatch: `<path fill="#6256bb" d="M9 4h7v2h-6v14H8V13H4v-2h4V4zm0 7h7v2H9zm0 7h7v2H9z"/>
    <path fill="#11699f" d="M1 9h6v7H1Z"/><path fill="#56c3ef" d="M1 9h6v5H1Z"/>
    <path fill="#582bb0" d="M15 2h7v7h-7Zm0 7h7v7h-7zm0 7h7v7h-7Z"/>
    <path fill="#a586ff" d="M15 2h7v5h-7Zm0 7h7v5h-7zm0 7h7v5h-7Z"/>
    <path fill="#e1cffc" d="M16 3h3v1h-3zm0 7h3v1h-3zm0 7h3v1h-3Z"/>`,
  shield: `<path fill="#11634f" d="M10 1h4v1h3v1h4v10h-1v3h-2v2h-2v2h-2v2h-4v-2H8v-2H6v-2H4v-3H3V3h4V2h3Z"/>
    <path fill="#38bb82" d="M10 2h4v1h3v1h3v9h-1v2h-2v2h-2v2h-2v1h-2v-1H9v-2H7v-2H5v-2H4V4h3V3h3Z"/>
    <path fill="#26916d" d="M12 2h2v1h3v1h3v9h-1v2h-2v2h-2v2h-2v1h-1Z"/>
    <path fill="#eaffea" d="M6 10h2v2h2v1h1v-2h2V9h2V7h3v3h-2v2h-2v2h-2v2H9v-2H7v-2H6Z"/>`,
  leaf: `<path fill="#11724c" d="M2 20h2v-3H3v-6h2V9h2V7h3V5h5V4h4V2h3v10h-2v4h-2v2h-3v2H7v2H2Z"/>
    <path fill="#36bb70" d="M5 16v-5h2V9h3V7h5V6h4V4h2v7h-2v4h-2v2h-3v1H8v-2Z"/>
    <path fill="#83e477" d="M5 16v-5h2V9h3V7h5V6h4V4h2v3h-3v2h-4v2h-3v2H8v3Z"/>
    <path fill="#167955" d="M4 17h3v-2h3v-2h3v-2h2V9h2v3h-2v2h-2v1h-2v2H8v2H4Z"/>`,
  match: `<path fill="#334b9c" d="M10 7h4v4h3v2h-4v5H5v-3h5Zm-3 9h11v2H7Z"/>
    <path fill="#6350c9" d="M8 1h8v8H8Z"/><path fill="#a486ff" d="M9 2h6v5H9Z"/>
    <path fill="#2878bf" d="M1 14h8v8H1Z"/><path fill="#6dc3f8" d="M2 15h6v5H2Z"/>
    <path fill="#c85733" d="M15 14h8v8h-8Z"/><path fill="#ff956c" d="M16 15h6v5h-6Z"/>
    <path fill="#fff" opacity=".7" d="M10 3h2v1h-2ZM3 16h2v1H3Zm14 0h2v1h-2Z"/>`,
  wand: `<path fill="#5736a3" d="M2 18h2v-2h2v-2h2v-2h2v-2h2V8h3v2h2v3h-2v2h-2v2h-2v2H9v2H7v2H4v-2H2Z"/>
    <path fill="#ab8afd" d="M3 18h2v-2h2v-2h2v-2h2v2h1v2h-2v2H8v2H6v2H5v-2H3Z"/>
    <path fill="#f4c9ff" d="M11 11h2V9h2v2h1v2h-2v2h-1v-2h-2Z"/>
    <path fill="#f8ad1d" d="M17 1h2v3h3v2h-3v3h-2V6h-3V4h3ZM5 3h2v2h2v2H7v2H5V7H3V5h2Zm13 12h2v2h2v2h-2v2h-2v-2h-2v-2h2Z"/>`,
  python: `<path fill="#215093" d="M9 1h6v1h2v2h1v6h-1v2h-2v1H8v1H7v5H4v-1H2v-2H1v-6h1V8h2V7h8V6H7V3h1V2h1Z"/>
    <path fill="#4b9cdc" d="M9 2h6v1h2v7h-1v1h-1v1H8v1H6v5H4v-1H3v-2H2v-5h1V9h1V8h9V5H8V3h1Z"/>
    <path fill="#e1a42d" d="M19 6h2v1h1v2h1v6h-1v2h-2v1h-8v1h6v2h-2v1h-1v1H9v-1H7v-2H6v-5h1v-2h2v-1h7v-1h2V6Z"/>
    <path fill="#ffdb51" d="M19 7h2v3h1v5h-1v1h-2v1h-8v2h5v2h-1v1H9v-1H8v-1H7v-5h2v-2h7v-1h2v-2h1Z"/>
    <path fill="white" d="M10 3h2v2h-2zm3 16h2v2h-2z"/>`,
  types: `<path fill="#6737c1" d="M4 4h4v3H6v4H4v2h2v5h2v3H4v-2H3v-4H1V9h2V6h1Zm16 0h-4v3h2v4h2v2h-2v5h-2v3h4v-2h1v-4h2V9h-2V6h-1Z"/>
    <path fill="#a374f9" d="M4 3h4v2H5v5H3v3h2v4h3v2H4v-2H3v-4H1v-3h2V5h1Zm16 0h-4v2h3v5h2v3h-2v4h-3v2h4v-2h1v-4h2v-3h-2V5h-1Z"/>
    <path fill="#8549e7" d="M8 8h8v3h-3v6h-2v-6H8Z"/><path fill="#bf97ff" d="M8 8h8v1H8Z"/>`,
  layers: [12, 7, 2].map((top, i) => `<g transform="translate(0 ${top})">
    <path fill="#096c81" d="M1 4h2V3h2V2h3V1h2V0h4v1h2v1h3v1h2v1h2v3h-2v1h-2v1h-3v1h-2v1h-4v-1H8V9H5V8H3V7H1Z"/>
    <path fill="${["#039b96", "#19bfaa", "#46e2ca"][i]}" d="M1 4h2V3h2V2h3V1h2V0h4v1h2v1h3v1h2v1h2v1h-2v1h-2v1h-3v1h-2v1h-4V8H8V7H5V6H3V5H1Z"/>
    <path fill="#a4fbdf" d="M3 4h2V3h3V2h2V1h2v1h-2v1H8v1H5v1H3Z"/>
  </g>`).join(""),
  package: `<path fill="#a44c23" d="M2 6h3V4h4V2h6v2h4v2h3v13h-4v2h-4v2h-4v-2H6v-2H2Z"/>
    <path fill="#e98734" d="M3 7h4v2h4v12h-1v-1H6v-2H3Z"/><path fill="#ffc259" d="M12 10h5V8h4v10h-4v2h-4v1h-1Z"/>
    <path fill="#ffd891" d="M3 6h3V5h4V3h4v2h4v1h3v1h-5v2H8V7H3Z"/><path fill="#bd6828" d="M6 4h3v1h4v2h4v6h-2V8h-3V7H9V6H6Z"/>`,
  chain: `<path fill="#1562c8" d="M2 13h3v-3h4v3H7v2H5v4h5v-2h2v-2h3v4h-2v2h-2v2H4v-2H2Zm20-1h-3v3h-4v-3h2v-2h2V6h-5v2h-2v2H9V6h2V4h2V2h7v2h2Z"/>
    <path fill="#53a7ff" d="M2 12h3V9h4v2H7v2H5v5H2Zm20-1h-3v3h-4v-2h2v-2h2V5h-5v2h-2v2H9V5h2V3h2V1h7v2h2Z"/>
    <path fill="#4295ef" d="M7 14h2v-2h2v-2h2V8h4v3h-2v2h-2v2h-2v2H7Z"/>`,
  puzzle: `<path fill="#b83855" d="M2 7h6V3h2V1h4v2h2v4h5v5h-3v3h3v7H2v-6h3v-4H2Z"/>
    <path fill="#fb6783" d="M3 8h6V3h5v5h6v3h-3v5h3v4H3v-3h3v-6H3Z"/><path fill="#ffbaca" d="M9 3h5v1h-4v3H9ZM4 8h5v1H4Z"/>`,
};

export function motif(name: keyof typeof motifs) {
  return `<svg shape-rendering="crispEdges" width="42" height="42" viewBox="0 0 24 24" aria-hidden="true">${motifs[name]}</svg>`;
}

const cloud = `<svg viewBox="0 0 64 15" shape-rendering="crispEdges" aria-hidden="true">
  <path fill="currentColor" d="M0 14h5v-2h8V9h4V7h6V4h4V1h8v2h4v4h8v2h3v3h8v1h6v2H0Z"/>
  <path fill="#a1d7ff" opacity=".28" d="M6 14h8v-2h7v-2h6v2h10V9h8v2h3v2h10v1h6v1H6Z"/>
</svg>`;

export function scene() {
  return `<div class="sky" aria-hidden="true">
    <div class="cloud a">${cloud}</div><div class="cloud b">${cloud}</div>
    <div class="cloud c">${cloud}</div><div class="cloud d">${cloud}</div>
    <div class="hills">
      <picture>
        <source media="(max-width: 680px)" srcset="./assets/valley-small.png">
        <img src="./assets/valley.png" alt="">
      </picture>
      <div class="mascot">
        <img src="./assets/goo.png" alt="">
        <i></i><i></i>
      </div>
    </div>
  </div>`;
}
