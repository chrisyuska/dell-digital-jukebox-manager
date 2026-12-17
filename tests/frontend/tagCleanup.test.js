import test from 'node:test';
import assert from 'node:assert/strict';
import {
  DEFAULT_CLEANUP,
  cleanTrack,
  isOneCase,
  proposeFixes,
  removeJunk,
  removeLabels,
  splitArtistFromTitle,
  titleCase,
} from '../../dist-test/tagCleanup.js';

const song = (fields = {}) => ({
  id: 7, title: 'Title', artist: 'Artist', album: 'Album', genre: 'Rock', year: 0, track_nr: 0,
  length_sec: 200, bitrate_kbps: 192, filesize_bytes: 1, filename: '', codec: 'MP3', ...fields,
});
const options = (changes = {}) => ({ ...DEFAULT_CLEANUP, fields: { ...DEFAULT_CLEANUP.fields }, ...changes });

test('Title Case keeps small words lowercase inside, but not first or last', () => {
  assert.equal(titleCase('the sound of the city'), 'The Sound of the City');
  assert.equal(titleCase('STAIRWAY TO HEAVEN'), 'Stairway to Heaven');
  assert.equal(titleCase('what are you waiting for'), 'What Are You Waiting For');
  assert.equal(titleCase('return of the king: part ii'), 'Return of the King: Part II');
  assert.equal(titleCase('song for you (the remix)'), 'Song for You (The Remix)');
  assert.equal(titleCase('intro - the beginning'), 'Intro - The Beginning');
});

test('Title Case handles pronouns, contractions, hyphens, ordinals and names', () => {
  assert.equal(titleCase("i don't want to miss a thing"), "I Don't Want to Miss a Thing");
  assert.equal(titleCase("i'm a believer"), "I'm a Believer");
  assert.equal(titleCase('spider-man theme'), 'Spider-Man Theme');
  assert.equal(titleCase('rock-n-roll all nite'), 'Rock-n-Roll All Nite');
  assert.equal(titleCase('the 2ND law'), 'The 2nd Law');
  assert.equal(titleCase("o'brien's song"), "O'Brien's Song");
  assert.equal(titleCase('dj shadow live in the uk'), 'DJ Shadow Live in the UK');
});

test('Title Case on mixed-case text keeps the capitals it chose', () => {
  assert.equal(titleCase('Live at the BBC'), 'Live at the BBC');
  assert.equal(titleCase('Paul McCartney And Wings'), 'Paul McCartney and Wings');
  assert.equal(titleCase('My new iPod song'), 'My New iPod Song');
  assert.equal(titleCase('Back In Black by AC/DC'), 'Back in Black by AC/DC');
});

test('only ALL CAPS of two words or more, or all lowercase, counts as one case', () => {
  assert.equal(isOneCase('hello world'), true);
  assert.equal(isOneCase('HELLO WORLD'), true);
  assert.equal(isOneCase('ABBA'), false);
  assert.equal(isOneCase('AC/DC'), false);
  assert.equal(isOneCase('Hello World'), false);
  assert.equal(isOneCase('1999'), false);
});

test('junk: track numbers, extensions, underscores and stray dashes', () => {
  assert.equal(removeJunk('03 - Yellow', 'title'), 'Yellow');
  assert.equal(removeJunk('03. Yellow', 'title'), 'Yellow');
  assert.equal(removeJunk('03-Yellow', 'title'), 'Yellow');
  assert.equal(removeJunk('03 Yellow', 'title'), 'Yellow');
  assert.equal(removeJunk('1) Yellow', 'title'), 'Yellow');
  assert.equal(removeJunk('Yellow.mp3', 'title'), 'Yellow');
  assert.equal(removeJunk('yellow_submarine', 'title'), 'yellow submarine');
  assert.equal(removeJunk('  Yellow   Submarine - ', 'title'), 'Yellow Submarine');
  // Numbers that belong to the title stay
  assert.equal(removeJunk('99 Luftballons', 'title'), '99 Luftballons');
  assert.equal(removeJunk('1-800-273-8255', 'title'), '1-800-273-8255');
  assert.equal(removeJunk('7 Years', 'title'), '7 Years');
  assert.equal(removeJunk('1999', 'title'), '1999');
  // Track numbers only come off titles
  assert.equal(removeJunk('01 - Greatest Hits', 'album'), '01 - Greatest Hits');
});

test('labels like [Explicit] and (Official Video) come off; real brackets stay', () => {
  assert.equal(removeLabels('Song [Explicit]'), 'Song');
  assert.equal(removeLabels('Song (Official Music Video)'), 'Song');
  assert.equal(removeLabels('Song (Lyrics) [HQ]'), 'Song');
  assert.equal(removeLabels('Song [www.mp3site.com]'), 'Song');
  assert.equal(removeLabels('Song (feat. Someone)'), 'Song (feat. Someone)');
  assert.equal(removeLabels('Song (Live)'), 'Song (Live)');
});

test('"Artist - Title" titles lose the artist, or fill in a missing artist', () => {
  assert.deepEqual(splitArtistFromTitle('The Beatles - Help!', 'Beatles'), { title: 'Help!' });
  assert.deepEqual(splitArtistFromTitle('Coldplay - Yellow', null), { title: 'Yellow', artist: 'Coldplay' });
  assert.equal(splitArtistFromTitle('Intro - Live', 'Coldplay'), null);
  assert.equal(splitArtistFromTitle('Yellow', 'Coldplay'), null);
});

test('cleanTrack puts the rules together', () => {
  const messy = song({ title: '03 - coldplay - yellow [Explicit].mp3', artist: 'COLDPLAY', album: 'parachutes' });
  // ALL CAPS single words are left alone (could be a stylized name)
  assert.deepEqual(cleanTrack(messy, options()), { title: 'Yellow', artist: 'COLDPLAY', album: 'Parachutes' });

  const noArtist = song({ title: 'coldplay - yellow', artist: 'Unknown Artist' });
  assert.deepEqual(cleanTrack(noArtist, options()), { title: 'Yellow', artist: 'Coldplay', album: 'Album' });
  // With artists switched off, a missing artist isn't filled in
  const titlesOnly = options({ fields: { title: true, artist: false, album: false } });
  assert.equal(cleanTrack(noArtist, titlesOnly).artist, 'Unknown Artist');
  assert.equal(cleanTrack(noArtist, titlesOnly).title, 'Coldplay - Yellow');
});

test('fields that are off, placeholders, and case mode "none" are left alone', () => {
  const t = song({ title: 'hello world', artist: 'some band', album: 'Unknown Album' });
  const titleOnly = options({ fields: { title: true, artist: false, album: false } });
  assert.deepEqual(cleanTrack(t, titleOnly), { title: 'Hello World', artist: 'some band', album: 'Unknown Album' });
  assert.deepEqual(cleanTrack(t, options({ caseMode: 'none' })), { title: 'hello world', artist: 'some band', album: 'Unknown Album' });
  assert.equal(cleanTrack(song({ title: 'Track 7' }), options()).title, 'Track 7');
});

test('"title-case" recases mixed text; "fix-shouting" leaves it', () => {
  const t = song({ title: 'Welcome To The Jungle' });
  assert.equal(cleanTrack(t, options()).title, 'Welcome To The Jungle');
  assert.equal(cleanTrack(t, options({ caseMode: 'title-case' })).title, 'Welcome to the Jungle');
});

test('proposeFixes lists only songs that change, with the fields that change', () => {
  const tracks = [
    song({ id: 1, title: 'fine already', artist: 'Band' }),
    song({ id: 2, title: 'Fine Already', artist: 'Band' }),
  ];
  const fixes = proposeFixes(tracks, options());
  assert.equal(fixes.length, 1);
  assert.equal(fixes[0].track.id, 1);
  assert.deepEqual(fixes[0].changed, ['title']);
  assert.equal(fixes[0].after.title, 'Fine Already');
});
