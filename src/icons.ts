// Icons drawn as inline SVG rather than emoji or symbol characters, which look different on
// every system and are missing entirely where no font has them (Linux and WSL often have no emoji font)

const stroke = (paths: string) =>
  `<svg class="svg-icon stroke" viewBox="0 0 24 24" aria-hidden="true">${paths}</svg>`;
const solid = (paths: string) =>
  `<svg class="svg-icon solid" viewBox="0 0 24 24" aria-hidden="true">${paths}</svg>`;

export const ICONS = {
  play: solid('<path d="M7 4.5v15L19.5 12z"/>'),
  pause: solid('<path d="M6 5h4v14H6zM14 5h4v14h-4z"/>'),
  trash: stroke('<path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v6M14 11v6"/>'),
  close: stroke('<path d="M6 6l12 12M18 6L6 18"/>'),
  up: stroke('<path d="M6 15l6-6 6 6"/>'),
  down: stroke('<path d="M6 9l6 6 6-6"/>'),
  grip: solid('<circle cx="9" cy="6" r="1.6"/><circle cx="15" cy="6" r="1.6"/><circle cx="9" cy="12" r="1.6"/><circle cx="15" cy="12" r="1.6"/><circle cx="9" cy="18" r="1.6"/><circle cx="15" cy="18" r="1.6"/>'),
};
