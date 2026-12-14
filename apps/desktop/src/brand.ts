export type ArtThemeId = 'moonlit-engawa' | 'august-sky' | 'classroom-dusk';

export interface ArtThemeMeta {
  id: ArtThemeId;
  shortLabel: string;
  label: string;
  eraNote: string;
}

export const ART_THEMES: ArtThemeMeta[] = [
  {
    id: 'moonlit-engawa',
    shortLabel: 'Moonlit',
    label: 'Moonlit Engawa (Midnight Porch)',
    eraNote: "Spirited Away · Natsume's Book of Friends",
  },
  {
    id: 'august-sky',
    shortLabel: 'August',
    label: 'August Sky (Summer Clouds)',
    eraNote: 'Summer Wars · Hyouka · Your Name',
  },
  {
    id: 'classroom-dusk',
    shortLabel: '5 PM',
    label: 'Dim Classroom Dusk (5 PM Sunset)',
    eraNote: 'Clannad · Toradora! · Hyouka',
  },
];

export function normalizeTheme(raw: string | null | undefined): ArtThemeId {
  if (raw === 'august-sky') {
    return 'august-sky';
  }
  if (raw === 'classroom-dusk' || raw === 'sumi-washi') {
    return 'classroom-dusk';
  }
  return 'moonlit-engawa';
}

export interface BrandConfig {
  appName: string;
  tagline: string;
  defaultWakeName: string;
  defaultTheme: ArtThemeId;
}

export const BRAND: BrandConfig = {
  appName: 'Oto',
  tagline: 'Hold a key. Speak. Clean text lands wherever your cursor is.',
  defaultWakeName: 'Oto',
  defaultTheme: 'moonlit-engawa',
};

export const OTO_MARK_SVG = `<svg viewBox="0 0 64 64" width="18" height="18" fill="none" aria-hidden="true">
  <circle cx="32" cy="8.5" r="3" fill="none" stroke="currentColor" stroke-width="3.2" />
  <path d="M 14.5 31 C 14.5 17.5 21.5 11.5 32 11.5 C 42.5 11.5 49.5 17.5 49.5 31 Z" fill="currentColor" />
  <circle cx="32" cy="35.2" r="4.8" fill="currentColor" />
  <path d="M 29.8 41.8 C 28.8 47.6 25.0 51.6 22.0 57.2 L 31.2 58.2 C 34.4 52.4 37.2 47.6 36.2 41.8 Z" fill="currentColor" />
</svg>`;

/**
 * Draw the crisp Glass Furin silhouette centered at (cx, cy), scaled to `size`
 * in CSS pixels, with an optional wind-sway tilt around the top hanging loop.
 */
export function drawOtoMark(
  g: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  size: number,
  color: string,
  tiltRad = 0
): void {
  const s = size / 64;
  g.save();
  g.translate(cx, cy - 23 * s);
  if (tiltRad !== 0) {
    g.rotate(tiltRad);
  }
  g.translate(-32 * s, -9 * s);
  g.scale(s, s);

  g.fillStyle = color;
  g.strokeStyle = color;

  // Top hanging loop
  g.lineWidth = 3.6;
  g.beginPath();
  g.arc(32, 8.5, 3, 0, Math.PI * 2);
  g.stroke();

  // Bell dome
  g.beginPath();
  g.moveTo(14.5, 31);
  g.bezierCurveTo(14.5, 17.5, 21.5, 11.5, 32, 11.5);
  g.bezierCurveTo(42.5, 11.5, 49.5, 17.5, 49.5, 31);
  g.closePath();
  g.fill();

  // Clapper pearl
  g.beginPath();
  g.arc(32, 35.2, 4.8, 0, Math.PI * 2);
  g.fill();

  // Curved blank ribbon tail
  g.beginPath();
  g.moveTo(29.8, 41.8);
  g.bezierCurveTo(28.8, 47.6, 25.0, 51.6, 22.0, 57.2);
  g.lineTo(31.2, 58.2);
  g.bezierCurveTo(34.4, 52.4, 37.2, 47.6, 36.2, 41.8);
  g.closePath();
  g.fill();

  g.restore();
}
