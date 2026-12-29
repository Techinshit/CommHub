export type SourceSite = 'dcinside' | 'arcalive' | 'bluesky' | 'mastodon' | 'x';

export interface BoardSubscription {
  id: string;
  source: SourceSite;
  boardId: string;
  boardName: string;
  isMinorGallery?: boolean; // DCInside 마이너/미니 갤러리 구분
  conceptOnly?: boolean;    // 개념글/추천글 필터
  folder?: string;
}

export interface PostSummary {
  id: string;
  source: SourceSite;
  boardId: string;
  boardName: string;
  title: string;
  author: string;
  createdAt: string;
  commentCount: number;
  recommendCount: number;
  originalUrl: string;
  isNotice?: boolean;
}

export interface Comment {
  id: string;
  author: string;
  contentHtml: string;
  createdAt: string;
  depth: number;
}

export interface PostDetail extends PostSummary {
  contentHtml: string;
  comments: Comment[];
}

export interface DcDccon {
  packageIdx: string;
  detailIdx: string;
  imageUrl: string;
  alt: string;
}

export interface DcDcconTab {
  id: string;
  title: string;
  thumbnail: string;
  isRecent: boolean;
}

export interface DcDcconCatalog {
  tabs: DcDcconTab[];
  activeTabId: string;
  items: DcDccon[];
}

export interface DcBoardHead {
  id: string;
  name: string;
}

export interface ArcaCategory {
  id: string;
  name: string;
  hiddenPreview: boolean;
  spoilerAlert: boolean;
}

export interface ArcaEmoticonSet {
  id: number;
  title: string;
  thumbnail: string;
  count: number;
}

export interface ArcaEmoticon {
  id: number;
  imageUrl: string;
}

export interface SessionStatus {
  dcinside: {
    loggedIn: boolean;
    cookieCount: number;
    updatedAt: string | null;
  };
  arcalive: {
    loggedIn: boolean;
    cookieCount: number;
    updatedAt: string | null;
  };
  x: {
    loggedIn: boolean;
    cookieCount: number;
    updatedAt: string | null;
    optIn: boolean;
    error: string | null;
  };
}

export interface UpdateInfo {
  currentVersion: string;
  latestVersion: string;
  hasUpdate: boolean;
  releaseUrl: string;
  publishedAt: string | null;
  notes: string | null;
  downloadUrl: string | null;
  assetName: string | null;
}

export interface FetchPostsInput {
  boards: BoardSubscription[];
  page: number;
  sourceFilter: 'all' | SourceSite;
  searchQuery: string;
  conceptOnly: boolean;
  categoryId?: string;
}
