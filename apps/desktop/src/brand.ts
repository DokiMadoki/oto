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
  kanji: string;
  tagline: string;
  defaultWakeName: string;
  defaultTheme: ArtThemeId;
}

export const BRAND: BrandConfig = {
  appName: 'Oto',
  kanji: '音',
  tagline: 'Hold a key. Speak. Clean text lands wherever your cursor is.',
  defaultWakeName: 'Oto',
  defaultTheme: 'moonlit-engawa',
};
