// Cleanup rules for song titles, artists and albums ("Fix Titles"). Everything here works on
// text alone, without the internet, and proposes changes that the user reviews before they're saved.
import type { Track } from './utils';

export type TagField = 'title' | 'artist' | 'album';
export const TAG_FIELDS: TagField[] = ['title', 'artist', 'album'];

/**
 * - `fix-shouting`: only text that's ALL CAPS or all lowercase gets Title Case
 * - `title-case`: everything gets Title Case (words like "iPod", "McCartney" and "DJ" are kept)
 * - `none`: capitals are left alone
 */
export type CaseMode = 'fix-shouting' | 'title-case' | 'none';

export interface CleanupOptions {
  fields: Record<TagField, boolean>;
  caseMode: CaseMode;
  /** Track numbers, file extensions, underscores and extra spaces */
  removeJunk: boolean;
  /** Labels such as [Explicit] or (Official Video) */
  removeLabels: boolean;
  /** "Artist - Title" in the title: take the artist out (or move it to an empty artist field) */
  splitArtist: boolean;
}

export const DEFAULT_CLEANUP: CleanupOptions = {
  fields: { title: true, artist: true, album: true },
  caseMode: 'fix-shouting',
  removeJunk: true,
  removeLabels: true,
  splitArtist: true,
};

/** New text for some of a song's fields, as the update_track_tags command takes it */
export type TagEdit = Partial<Record<TagField, string>>;

/** The longest title, artist or album the player is sent (DjManager::MAX_TAG_CHARS in Rust) */
export const MAX_TAG_CHARS = 250;

/** A song whose tags would change: `after` has every field, changed or not */
export interface TagFix {
  track: Track;
  after: Record<TagField, string>;
  changed: TagField[];
}

/** What the app shows when the player has no artist or album (see track_from_tag in Rust) */
export const UNKNOWN_ARTIST = 'Unknown Artist';
export const UNKNOWN_ALBUM = 'Unknown Album';

/** True when the field holds the app's stand-in text rather than a tag from the player */
export function isPlaceholder(track: Track, field: TagField): boolean {
  const value = track[field];
  if (field === 'artist') return value === UNKNOWN_ARTIST;
  if (field === 'album') return value === UNKNOWN_ALBUM;
  return value === `Track ${track.id}`;
}

// ---------- Capitalization ----------

/** Words kept lowercase inside a title (but not first, last, or after a colon, dash or bracket) */
const SMALL_WORDS = new Set([
  'a', 'an', 'and', 'as', 'at', 'but', 'by', 'for', 'in', 'nor', 'of', 'on', 'or', 'per', 'the', 'to', 'vs', 'vs.', 'via', 'n', "'n'", "'n",
]);

/** Words written in capitals when the text they're in was all one case */
const UPPER_WORDS = new Set([
  'dj', 'mc', 'usa', 'uk', 'nyc', 'tv', 'ufo', 'r&b', 'ac/dc', 'ep', 'lp', 'cd', 'ok',
  'ii', 'iii', 'iv', 'vi', 'vii', 'viii', 'ix', 'xi', 'xii', 'xiii', 'xiv', 'xv', 'xx',
]);

const hasLetters = (text: string) => /\p{L}/u.test(text);
const isUpper = (text: string) => hasLetters(text) && text === text.toUpperCase() && text !== text.toLowerCase();
const isLower = (text: string) => hasLetters(text) && text === text.toLowerCase() && text !== text.toUpperCase();

/**
 * Whether text is shouting (ALL CAPS) or all lowercase. A single word in capitals doesn't count:
 * artists like ABBA, KISS, INXS and AC/DC are written that way on purpose.
 */
export function isOneCase(text: string): boolean {
  if (isLower(text)) return true;
  if (!isUpper(text)) return false;
  return text.split(/\s+/).filter(hasLetters).length >= 2;
}

/** Capitalize the first letter, and the letter after O' (O'Brien) */
function capitalizeWord(word: string): string {
  const fixed = word.replace(/\p{L}/u, c => c.toUpperCase());
  return fixed.replace(/^(\W*O')(\p{Ll})/u, (_, pre, c) => pre + c.toUpperCase());
}

/** One word's Title Case. `oneCase` says the whole text was one case, so its capitals tell nothing. */
function titleCaseWord(word: string, forceCapital: boolean, oneCase: boolean): string {
  // Hyphenated words: each part is a word (Spider-Man, Jay-Z), except the n in Rock-n-Roll
  if (/\p{L}-\p{L}/u.test(word)) {
    return word
      .split('-')
      .map((part, i) => (i > 0 && /^n$/i.test(part) ? part.toLowerCase() : titleCaseWord(part, i === 0 ? forceCapital : true, oneCase)))
      .join('-');
  }
  const core = word.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '');
  const lower = word.toLowerCase();
  const coreLower = core.toLowerCase();

  // Ordinals and words with digits: 2ND → 2nd, MP3 stays
  if (/\p{N}/u.test(core)) {
    return /^\d+(st|nd|rd|th)$/i.test(core) ? lower : word;
  }
  if (!oneCase) {
    // Capitals the text chose stay: DJ, AC/DC, iPod, McCartney
    if (core.length >= 2 && isUpper(core)) return word;
    if (/\p{Lu}/u.test(core.slice(1))) return word;
  }
  if (oneCase && UPPER_WORDS.has(coreLower)) return word.toUpperCase();
  if (coreLower === 'i' || coreLower.startsWith("i'")) return capitalizeWord(lower);
  if (!forceCapital && SMALL_WORDS.has(lower.replace(/[,;:]$/, ''))) return lower;
  return capitalizeWord(oneCase ? lower : word);
}

/** Title Case, keeping small words like "of" and "the" lowercase inside the text */
export function titleCase(text: string, oneCase = isOneCase(text)): string {
  const parts = text.split(/(\s+)/);
  const words = parts.map((p, i) => (i % 2 === 0 ? p : null));
  const lastWord = words.reduce<number>((last, w, i) => (w && hasLetters(w) ? i : last), -1);
  let startOfPhrase = true;
  return parts
    .map((part, i) => {
      if (i % 2 === 1 || part === '') return part;
      // Words starting a bracket, or after a colon or dash, start a phrase
      const opensPhrase = /^[([{"“]/.test(part);
      const result = hasLetters(part) ? titleCaseWord(part, startOfPhrase || opensPhrase || i === lastWord, oneCase) : part;
      startOfPhrase = /[:.!?]$/.test(part) || /^[-–—/|]+$/.test(part);
      return result;
    })
    .join('');
}

// ---------- Cleanup ----------

const AUDIO_EXTENSION = /\.(mp3|wma|wav|m4a|aac|flac|ogg)$/i;

/** "03 - Title", "03. Title", "1) Title", "03-Title", "03 Title" (only with a leading zero) */
const LEADING_TRACK_NUMBER = /^(?:\d{1,3}\s*[-–.)]\s+|\d{1,3}\s+[-–]\s*|0\d\s*[-–._]\s*|0\d\s+|\[\d{1,3}\]\s*)(?=\S)/;

/** Bracketed labels that aren't part of a name */
const LABEL = /\s*[[(]\s*(?:explicit(?: version)?|clean(?: version)?|official(?: music| lyric)? (?:video|audio)|lyric video|lyrics?|audio|hq|hd|free download|www\.[^\])]*|[^\])\s]*\.(?:com|net|org|ru|info))\s*[\])]/gi;

function tidySpaces(text: string): string {
  return text
    .replace(/\s+/g, ' ')
    .replace(/([([{])\s+/g, '$1')
    .replace(/\s+([)\]},])/g, '$1')
    .replace(/[([{]\s*[)\]}]/g, '')
    .replace(/\s+/g, ' ')
    .trim();
}

/** Underscores, a file extension, stray dashes at either end, and (for titles) a track number */
export function removeJunk(text: string, field: TagField): string {
  let s = text.replace(AUDIO_EXTENSION, '');
  if (!/\s/.test(s.trim()) || /_/.test(s)) s = s.replace(/_+/g, ' ');
  s = s.trim();
  if (field === 'title') {
    const stripped = s.replace(LEADING_TRACK_NUMBER, '');
    if (stripped.trim()) s = stripped;
  }
  s = s.replace(/^[\s\-–—~|]+|[\s\-–—~|]+$/g, '');
  return tidySpaces(s) || text.trim();
}

export function removeLabels(text: string): string {
  const s = tidySpaces(text.replace(LABEL, ''));
  return s || text.trim();
}

const comparable = (text: string) => text.toLowerCase().replace(/^the\s+/, '').replace(/[^\p{L}\p{N}]+/gu, '');

/**
 * "Artist - Title" in a title. Returns the title without the artist when the artist matches,
 * or both parts when the song has no artist yet; null when the title doesn't look like that.
 */
export function splitArtistFromTitle(title: string, artist: string | null): { title: string; artist?: string } | null {
  const m = title.match(/^(.+?)\s+[-–—]\s+(.+)$/);
  if (!m) return null;
  const [, left, right] = m;
  if (!comparable(left) || !comparable(right)) return null;
  if (artist === null) return { title: right.trim(), artist: left.trim() };
  if (comparable(left) === comparable(artist)) return { title: right.trim() };
  return null;
}

function cleanField(text: string, field: TagField, options: CleanupOptions): string {
  let s = text;
  if (options.removeJunk) s = removeJunk(s, field);
  if (options.removeLabels) s = removeLabels(s);
  return s;
}

function applyCase(text: string, mode: CaseMode): string {
  if (mode === 'none') return text;
  const oneCase = isOneCase(text);
  if (mode === 'fix-shouting' && !oneCase) return text;
  return titleCase(text, oneCase);
}

/** The cleaned-up title, artist and album for a song; fields the options leave out stay as they are */
export function cleanTrack(track: Track, options: CleanupOptions): Record<TagField, string> {
  const after: Record<TagField, string> = { title: track.title, artist: track.artist, album: track.album };
  for (const field of TAG_FIELDS) {
    if (options.fields[field] && !isPlaceholder(track, field)) after[field] = cleanField(after[field], field, options);
  }

  if (options.fields.title && options.splitArtist && !isPlaceholder(track, 'title')) {
    const noArtist = isPlaceholder(track, 'artist');
    if (!noArtist || options.fields.artist) {
      const split = splitArtistFromTitle(after.title, noArtist ? null : after.artist);
      if (split) {
        after.title = split.title;
        if (split.artist) after.artist = cleanField(split.artist, 'artist', options);
      }
    }
  }

  for (const field of TAG_FIELDS) {
    const filledIn = field === 'artist' && after.artist !== track.artist;
    if ((options.fields[field] && !isPlaceholder(track, field)) || filledIn) {
      after[field] = applyCase(after[field], options.caseMode);
    }
  }
  return after;
}

/** The songs the options would change, with their new tags */
export function proposeFixes(tracks: Track[], options: CleanupOptions): TagFix[] {
  const fixes: TagFix[] = [];
  for (const track of tracks) {
    const after = cleanTrack(track, options);
    const changed = TAG_FIELDS.filter(f => after[f] !== track[f] && after[f].trim() !== '');
    if (changed.length > 0) fixes.push({ track, after, changed });
  }
  return fixes;
}
