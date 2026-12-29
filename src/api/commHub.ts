import { invoke } from '@tauri-apps/api/core';
import type {
  ArcaCategory,
  ArcaEmoticon,
  ArcaEmoticonSet,
  BoardSubscription,
  Comment,
  DcBoardHead,
  DcDcconCatalog,
  FetchPostsInput,
  PostDetail,
  PostSummary,
  SessionStatus,
  SourceSite,
  UpdateInfo,
} from '../types';

export const commHubApi = {
  getSubscriptions: () => invoke<BoardSubscription[]>('get_subscriptions'),
  saveSubscriptions: (boards: BoardSubscription[]) =>
    invoke<void>('save_subscriptions', { boards }),

  getSessionStatus: () => invoke<SessionStatus>('get_session_status'),
  openLoginWindow: (source: SourceSite) =>
    invoke<void>('open_login_window', { source }),
  captureAndSaveCookies: (source: SourceSite) =>
    invoke<SessionStatus>('capture_and_save_cookies', { source }),
  setXOptIn: (enabled: boolean) =>
    invoke<SessionStatus>('set_x_opt_in', { enabled }),
  clearSession: (source: SourceSite) =>
    invoke<SessionStatus>('clear_session', { source }),
  resetAppData: () => invoke<SessionStatus>('reset_app_data'),
  checkForUpdate: () => invoke<UpdateInfo>('check_for_update'),

  fetchUnifiedPosts: (input: FetchPostsInput) =>
    invoke<PostSummary[]>('fetch_unified_posts', { input }),
  fetchPostDetail: (
    source: SourceSite,
    boardId: string,
    postId: string,
    isMinorGallery?: boolean,
  ) =>
    invoke<PostDetail>('fetch_post_detail', {
      source,
      boardId,
      postId,
      isMinorGallery: isMinorGallery ?? false,
    }),

  proxyImageDataUrl: (source: 'dcinside' | 'arcalive', imageUrl: string) =>
    invoke<string>('proxy_image_data_url', { source, imageUrl }),

  openExternalUrl: (url: string) => invoke<void>('open_external_url', { url }),

  postComment: (
    source: 'dcinside' | 'arcalive',
    boardId: string,
    postId: string,
    content: string,
    nickname: string,
    password: string,
    dccon?: { packageIdx: string; detailIdx: string } | null,
    emoticon?: { setId: number; itemId: number } | null,
  ) =>
    invoke<Comment[]>('post_comment', {
      source,
      boardId,
      postId,
      content,
      nickname,
      password,
      dccon: dccon ?? null,
      emoticon: emoticon ?? null,
    }),

  listDcDcconCatalog: (boardId: string, categoryId?: string) =>
    invoke<DcDcconCatalog>('list_dc_dccon_catalog', {
      boardId,
      categoryId: categoryId ?? null,
    }),

  mediaProxyUrl: (source: 'dcinside' | 'arcalive', url: string) =>
    invoke<string>('media_proxy_url', { source, url }),

  listDcBoardHeads: (boardId: string, isMinorGallery = false) =>
    invoke<DcBoardHead[]>('list_dc_board_heads', { boardId, isMinorGallery }),

  listArcaCategories: (boardId: string) =>
    invoke<ArcaCategory[]>('list_arca_categories', { boardId }),

  listArcaEmoticonSets: () =>
    invoke<ArcaEmoticonSet[]>('list_arca_emoticon_sets'),

  listArcaEmoticons: (setId: number) =>
    invoke<ArcaEmoticon[]>('list_arca_emoticons', { setId }),
};
