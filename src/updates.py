"""Turns GitHub releases into what the app shows: is there a newer version, and what changed."""
import re

HEBREW_MARKER = re.compile(r'^#{2,4}\s*עברית\s*$', re.MULTILINE)
# Parts of the release notes that matter on the download page, not inside the app
SKIPPED_HEADINGS = ('how to update',)
SKIPPED_LINES = ('sha-256', 'עדכון:', 'מגרסה ')


def parse_version(text):
    return tuple(int(n) for n in re.findall(r'\d+', str(text)))


def release_version(release):
    return str(release.get('tag_name', '')).lstrip('vV').strip('.')


def notes_for_language(body, lang):
    """Release notes are written in English, then optionally '### עברית' and the Hebrew text."""
    parts = HEBREW_MARKER.split(str(body or '').replace('\r\n', '\n'), maxsplit=1)
    if lang == 'he' and len(parts) > 1:
        return parts[1]
    return parts[0]


def plain(text):
    text = re.sub(r'\[([^\]]*)\]\([^)]*\)', r'\1', text)  # links: keep the words
    return text.replace('**', '').replace('`', '').strip()


def note_blocks(body, lang):
    """The notes as a list of {'type': 'heading'|'item'|'text', 'text': ...} (plain text only)."""
    blocks = []
    skipping = False
    for line in notes_for_language(body, lang).split('\n'):
        line = line.strip()
        if not line or set(line) <= {'-', '*', '_'}:
            continue
        if line.startswith('#'):
            title = plain(line.lstrip('#'))
            skipping = title.lower().startswith(SKIPPED_HEADINGS)
            # "## RubyDown 1.4.0" repeats the version shown above the notes
            if not skipping and not title.startswith('RubyDown '):
                blocks.append({'type': 'heading', 'text': title})
            continue
        if skipping or plain(line).lower().startswith(SKIPPED_LINES):
            continue
        item = re.match(r'^(?:[-*]|\d+\.)\s+(.*)', line)
        blocks.append({'type': 'item' if item else 'text', 'text': plain(item.group(1) if item else line)})
    return blocks


def changes_between(releases, old_version, new_version, lang):
    """Notes of every release after old_version, up to new_version, newest first.
    Without an old version (settings from before it was saved) only new_version is returned."""
    new = parse_version(new_version)
    old = parse_version(old_version) if old_version else None
    found = []
    for release in releases:
        if release.get('draft') or release.get('prerelease'):
            continue
        version = parse_version(release_version(release))
        if version > new or (version <= old if old is not None else version != new):
            continue
        blocks = note_blocks(release.get('body'), lang)
        if blocks:
            found.append((version, {'version': release_version(release), 'blocks': blocks}))
    return [entry for _, entry in sorted(found, key=lambda pair: pair[0], reverse=True)]
