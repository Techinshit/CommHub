import type { SourceSite } from '../types';

export const SOURCE_SHORT_LABELS: Record<SourceSite, string> = {
  dcinside: 'DC',
  arcalive: '아카',
  bluesky: 'Bluesky',
  mastodon: 'Mastodon',
  x: 'X',
};

export const SOURCE_FULL_LABELS: Record<SourceSite, string> = {
  dcinside: 'DCInside',
  arcalive: '아카라이브',
  bluesky: 'Bluesky',
  mastodon: 'Mastodon',
  x: 'X (트위터)',
};

export const isSnsSource = (
  source: SourceSite,
): source is 'bluesky' | 'mastodon' | 'x' =>
  source === 'bluesky' || source === 'mastodon' || source === 'x';
