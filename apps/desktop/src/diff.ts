export type DiffOp = 'equal' | 'del' | 'ins';

export interface DiffSegment {
  op: DiffOp;
  text: string;
}

export interface DictSuggestion {
  from: string;
  to: string;
}

function tokenizeWords(s: string): string[] {
  return s.trim().split(/\s+/).filter(Boolean);
}

/** Compute a lightweight word-level LCS diff between raw and polished text. */
export function diffWords(raw: string, polished: string): {
  segments: DiffSegment[];
  suggestions: DictSuggestion[];
} {
  const a = tokenizeWords(raw);
  const b = tokenizeWords(polished);
  const n = a.length;
  const m = b.length;

  // Guard against extreme transcripts by falling back to whole-block diff if > 320 words.
  if (n > 320 || m > 320) {
    return {
      segments: [
        ...(raw.trim() ? [{ op: 'del' as const, text: raw.trim() }] : []),
        ...(polished.trim() ? [{ op: 'ins' as const, text: polished.trim() }] : []),
      ],
      suggestions: [],
    };
  }

  const dp: Uint16Array[] = Array.from({ length: n + 1 }, () => new Uint16Array(m + 1));
  for (let i = n - 1; i >= 0; i--) {
    for (let j = m - 1; j >= 0; j--) {
      if (a[i] === b[j]) {
        dp[i][j] = dp[i + 1][j + 1] + 1;
      } else {
        dp[i][j] = Math.max(dp[i + 1][j], dp[i][j + 1]);
      }
    }
  }

  const rawOps: DiffSegment[] = [];
  let i = 0;
  let j = 0;
  while (i < n && j < m) {
    if (a[i] === b[j]) {
      rawOps.push({ op: 'equal', text: a[i] });
      i++;
      j++;
    } else if (dp[i + 1][j] >= dp[i][j + 1]) {
      rawOps.push({ op: 'del', text: a[i] });
      i++;
    } else {
      rawOps.push({ op: 'ins', text: b[j] });
      j++;
    }
  }
  while (i < n) rawOps.push({ op: 'del', text: a[i++] });
  while (j < m) rawOps.push({ op: 'ins', text: b[j++] });

  const segments: DiffSegment[] = [];
  for (const seg of rawOps) {
    const prev = segments[segments.length - 1];
    if (prev && prev.op === seg.op) {
      prev.text += ' ' + seg.text;
    } else {
      segments.push({ ...seg });
    }
  }

  const suggestions: DictSuggestion[] = [];
  const seen = new Set<string>();
  const stripPunct = (s: string) => s.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '');
  for (let k = 0; k + 1 < segments.length; k++) {
    const cur = segments[k];
    const nxt = segments[k + 1];
    if (cur.op === 'del' && nxt.op === 'ins') {
      const from = stripPunct(cur.text);
      const to = stripPunct(nxt.text);
      if (
        from &&
        to &&
        from !== to &&
        from.length <= 40 &&
        to.length <= 40 &&
        from.split(/\s+/).length <= 3 &&
        to.split(/\s+/).length <= 3
      ) {
        const key = `${from.toLowerCase()}->${to}`;
        if (!seen.has(key)) {
          seen.add(key);
          suggestions.push({ from, to });
          if (suggestions.length >= 8) break;
        }
      }
    }
  }

  return { segments, suggestions };
}
