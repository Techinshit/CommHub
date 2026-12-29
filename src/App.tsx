import React, { useEffect, useMemo, useState } from 'react';
import { QueryClient, QueryClientProvider, useQuery } from '@tanstack/react-query';
import { listen } from '@tauri-apps/api/event';
import {
  AlertTriangle,
  Download,
  Plus,
  RefreshCw,
  Search,
  Settings,
  Trash2,
  Layers,
} from 'lucide-react';
import type {
  BoardSubscription,
  PostDetail,
  PostSummary,
  SessionStatus,
  SourceSite,
  UpdateInfo,
} from './types';
import { commHubApi } from './api/commHub';
import { ReaderPane } from './components/ReaderPane';
import { SessionModal } from './components/SessionModal';
import { SOURCE_SHORT_LABELS, isSnsSource } from './lib/sources';
import './styles.css';

const queryClient = new QueryClient();

const DEFAULT_SUBSCRIPTIONS: BoardSubscription[] = [
  {
    id: 'dc-programming',
    source: 'dcinside',
    boardId: 'programming',
    boardName: '프로그래밍 갤',
    isMinorGallery: false,
    conceptOnly: false,
  },
  {
    id: 'arca-programming',
    source: 'arcalive',
    boardId: 'programming',
    boardName: '프로그래밍 채널',
    conceptOnly: false,
  },
];

const DEFAULT_SESSIONS: SessionStatus = {
  dcinside: { loggedIn: false, cookieCount: 0, updatedAt: null },
  arcalive: { loggedIn: false, cookieCount: 0, updatedAt: null },
  x: {
    loggedIn: false,
    cookieCount: 0,
    updatedAt: null,
    optIn: false,
    error: null,
  },
};

interface CategoryTab {
  id: string;
  name: string;
}

const HubWorkspace: React.FC = () => {
  const [subscriptions, setSubscriptions] = useState<BoardSubscription[]>(
    DEFAULT_SUBSCRIPTIONS,
  );
  const [activeBoardId, setActiveBoardId] = useState<string>('ALL');
  const [sourceFilter, setSourceFilter] = useState<'all' | SourceSite>('all');
  const [conceptOnly, setConceptOnly] = useState(false);
  const [categoryTabs, setCategoryTabs] = useState<CategoryTab[]>([]);
  const [categoryId, setCategoryId] = useState('');
  const [searchQuery, setSearchQuery] = useState('');
  const [page, setPage] = useState(1);

  const [selectedPost, setSelectedPost] = useState<PostSummary | null>(null);
  const [detail, setDetail] = useState<PostDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);

  const [sessions, setSessions] = useState<SessionStatus>(DEFAULT_SESSIONS);
  const [sessionModalOpen, setSessionModalOpen] = useState(false);
  const [sessionError, setSessionError] = useState<string | null>(null);
  const [storageError, setStorageError] = useState<string | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [dismissedUpdate, setDismissedUpdate] = useState<string | null>(() => {
    try {
      return window.localStorage.getItem('commhub:dismissedUpdate');
    } catch {
      return null;
    }
  });
  const [resetNonce, setResetNonce] = useState(0);

  // 갤/채널 추가 폼 상태
  const [newSource, setNewSource] = useState<SourceSite>('dcinside');
  const [newBoardId, setNewBoardId] = useState('');
  const [newBoardName, setNewBoardName] = useState('');
  const [newIsMinor, setNewIsMinor] = useState(true);

  useEffect(() => {
    commHubApi
      .getSubscriptions()
      .then((list) => {
        if (list.length > 0) setSubscriptions(list);
      })
      .catch(() => {});

    commHubApi
      .getSessionStatus()
      .then(setSessions)
      .catch(() => {});

    let unlisten: (() => void) | undefined;
    let unlistenError: (() => void) | undefined;
    listen<SessionStatus>('session-updated', (event) => {
      setSessions(event.payload);
      setSessionError(null);
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    listen<string>('session-error', (event) => {
      setSessionError(event.payload);
    })
      .then((fn) => {
        unlistenError = fn;
      })
      .catch(() => {});

    return () => {
      unlisten?.();
      unlistenError?.();
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    const timer = window.setTimeout(() => {
      commHubApi
        .checkForUpdate()
        .then((info) => {
          if (!cancelled && info.hasUpdate) setUpdateInfo(info);
        })
        .catch(() => {});
    }, 1200);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, []);

  const targetBoards = useMemo(() => {
    if (activeBoardId === 'ALL') return subscriptions;
    if (activeBoardId === 'SNS') {
      return subscriptions.filter((b) => isSnsSource(b.source));
    }
    return subscriptions.filter((b) => b.id === activeBoardId);
  }, [subscriptions, activeBoardId]);

  const availableSources = useMemo(
    () => Array.from(new Set(targetBoards.map((b) => b.source))),
    [targetBoards],
  );

  const snsOnlyTarget =
    activeBoardId === 'SNS' ||
    (targetBoards.length > 0 &&
      targetBoards.every((b) => isSnsSource(b.source)));

  const activeArcaBoard = useMemo(() => {
    if (activeBoardId === 'ALL') return null;
    const board = subscriptions.find((b) => b.id === activeBoardId);
    return board?.source === 'arcalive' ? board : null;
  }, [subscriptions, activeBoardId]);

  const activeDcBoard = useMemo(() => {
    if (activeBoardId === 'ALL') return null;
    const board = subscriptions.find((b) => b.id === activeBoardId);
    return board?.source === 'dcinside' ? board : null;
  }, [subscriptions, activeBoardId]);

  const activeCategoryId =
    activeArcaBoard || activeDcBoard ? categoryId : '';

  useEffect(() => {
    if (activeArcaBoard) {
      let cancelled = false;
      commHubApi
        .listArcaCategories(activeArcaBoard.boardId)
        .then((categories) => {
          if (!cancelled) setCategoryTabs(categories);
        })
        .catch(() => {
          if (!cancelled) setCategoryTabs([]);
        });
      return () => {
        cancelled = true;
      };
    }
    if (activeDcBoard) {
      let cancelled = false;
      commHubApi
        .listDcBoardHeads(
          activeDcBoard.boardId,
          activeDcBoard.isMinorGallery ?? false,
        )
        .then((heads) => {
          if (!cancelled) setCategoryTabs(heads);
        })
        .catch(() => {
          if (!cancelled) setCategoryTabs([]);
        });
      return () => {
        cancelled = true;
      };
    }
    setCategoryTabs([]);
  }, [
    activeArcaBoard?.id,
    activeArcaBoard?.boardId,
    activeDcBoard?.id,
    activeDcBoard?.boardId,
    activeDcBoard?.isMinorGallery,
    sessions.dcinside.updatedAt,
    sessions.arcalive.updatedAt,
  ]);

  const {
    data: posts = [],
    isFetching,
    error: postsError,
    refetch,
  } = useQuery({
    queryKey: [
      'unified-posts',
      targetBoards,
      page,
      sourceFilter,
      conceptOnly,
      searchQuery,
      activeCategoryId,
      sessions.dcinside.updatedAt,
      sessions.arcalive.updatedAt,
      sessions.x.updatedAt,
      sessions.x.optIn,
      resetNonce,
    ],
    queryFn: () =>
      commHubApi.fetchUnifiedPosts({
        boards: targetBoards,
        page,
        sourceFilter,
        conceptOnly,
        searchQuery: searchQuery.trim(),
        categoryId: activeCategoryId || undefined,
      }),
    staleTime: 30_000,
  });

  const loadPostDetail = async (post: PostSummary) => {
    setSelectedPost(post);
    setDetail(null);
    setDetailError(null);
    setDetailLoading(true);

    const sub = subscriptions.find(
      (b) => b.source === post.source && b.boardId === post.boardId,
    );

    try {
      const res = await commHubApi.fetchPostDetail(
        post.source,
        post.boardId,
        post.id,
        sub?.isMinorGallery ?? false,
      );
      setDetail(res);
    } catch (e) {
      setDetailError(String(e));
    } finally {
      setDetailLoading(false);
    }
  };

  const handleAddSubscription = async (e: React.FormEvent) => {
    e.preventDefault();
    const cleanId = newBoardId.trim().replace(/^@+/, '');
    if (!cleanId) return;

    const sns = isSnsSource(newSource);
    const item: BoardSubscription = {
      id: `${newSource}-${cleanId}-${Date.now()}`,
      source: newSource,
      boardId: cleanId,
      boardName:
        newBoardName.trim() || (sns ? `@${cleanId}` : cleanId),
      isMinorGallery: newSource === 'dcinside' ? newIsMinor : false,
      conceptOnly: false,
    };

    const next = [...subscriptions, item];
    setSubscriptions(next);
    setNewBoardId('');
    setNewBoardName('');
    try {
      await commHubApi.saveSubscriptions(next);
      setStorageError(null);
    } catch (e) {
      setStorageError(`구독 저장 실패: ${String(e)}`);
    }
  };

  const selectBoard = (id: string) => {
    setActiveBoardId(id);
    setSourceFilter('all');
    setPage(1);
    setCategoryId('');
    setCategoryTabs([]);
  };

  const handleRemoveSubscription = async (id: string) => {
    const next = subscriptions.filter((b) => b.id !== id);
    setSubscriptions(next);
    if (activeBoardId === id) selectBoard('ALL');
    try {
      await commHubApi.saveSubscriptions(next);
      setStorageError(null);
    } catch (e) {
      setStorageError(`구독 저장 실패: ${String(e)}`);
    }
  };

  const handleResetComplete = () => {
    setSubscriptions(DEFAULT_SUBSCRIPTIONS);
    setActiveBoardId('ALL');
    setSourceFilter('all');
    setConceptOnly(false);
    setCategoryTabs([]);
    setCategoryId('');
    setSearchQuery('');
    setPage(1);
    setSelectedPost(null);
    setDetail(null);
    setDetailError(null);
    setSessions(DEFAULT_SESSIONS);
    setSessionError(null);
    setStorageError(null);
    setNewSource('dcinside');
    setNewBoardId('');
    setNewBoardName('');
    setNewIsMinor(true);
    setDismissedUpdate(null);
    try {
      window.localStorage.clear();
      window.sessionStorage.clear();
    } catch {
      // WebView 저장소 접근이 막힌 환경은 무시한다.
    }
    queryClient.clear();
    setResetNonce((n) => n + 1);
  };

  const dismissUpdate = (version: string) => {
    setDismissedUpdate(version);
    try {
      window.localStorage.setItem('commhub:dismissedUpdate', version);
    } catch {
      // 저장 실패 시 현재 세션에서만 숨긴다.
    }
  };

  const openUpdate = (info: UpdateInfo) => {
    const url = info.downloadUrl ?? info.releaseUrl;
    commHubApi.openExternalUrl(url).catch(() => {});
  };

  const showUpdate =
    updateInfo?.hasUpdate && dismissedUpdate !== updateInfo.latestVersion;

  return (
    <div className="app-shell">
      {/* 좌측: 구독 갤/채널 & 세션 상태 */}
      <aside className="sidebar">
        <div className="brand-row">
          <Layers size={18} />
          <span>CommHub</span>
        </div>

        <button
          type="button"
          className="session-trigger"
          onClick={() => setSessionModalOpen(true)}
        >
          <span>로그인 세션</span>
          <span className="session-dots">
            <i className={sessions.dcinside.loggedIn ? 'on' : 'off'} title="DC" />
            <i className={sessions.arcalive.loggedIn ? 'on' : 'off'} title="Arca" />
            <i className={sessions.x.loggedIn ? 'on' : 'off'} title="X" />
          </span>
        </button>

        <div className="nav-list">
          <button
            type="button"
            className={`nav-item ${activeBoardId === 'ALL' ? 'active' : ''}`}
            onClick={() => selectBoard('ALL')}
          >
            전체 통합 피드
          </button>
          <button
            type="button"
            className={`nav-item ${activeBoardId === 'SNS' ? 'active' : ''}`}
            onClick={() => selectBoard('SNS')}
          >
            SNS 피드
          </button>
          {subscriptions.map((sub) => (
            <div key={sub.id} className="nav-row">
              <button
                type="button"
                className={`nav-item ${activeBoardId === sub.id ? 'active' : ''}`}
                onClick={() => selectBoard(sub.id)}
              >
                <span className={`dot ${sub.source}`} />
                <span className="truncate">{sub.boardName}</span>
              </button>
              <button
                type="button"
                className="tiny-del"
                onClick={() => handleRemoveSubscription(sub.id)}
                title="구독 해제"
              >
                <Trash2 size={13} />
              </button>
            </div>
          ))}
        </div>

        <form className="add-board-form" onSubmit={handleAddSubscription}>
          <div className="form-title">갤/채널 · SNS 계정 추가</div>
          <select
            value={newSource}
            onChange={(e) => setNewSource(e.target.value as SourceSite)}
          >
            <option value="dcinside">DCInside</option>
            <option value="arcalive">아카라이브</option>
            <option value="bluesky">Bluesky</option>
            <option value="mastodon">Mastodon</option>
            <option value="x">X (트위터)</option>
          </select>
          <input
            type="text"
            placeholder={
              newSource === 'bluesky'
                ? 'Bluesky 핸들 (예: alice.bsky.social)'
                : newSource === 'mastodon'
                  ? 'Mastodon 계정 (예: Gargron@mastodon.social)'
                  : newSource === 'x'
                    ? 'X 아이디 (예: elonmusk)'
                    : 'boardId (예: programming)'
            }
            value={newBoardId}
            onChange={(e) => setNewBoardId(e.target.value)}
          />
          {newSource === 'x' && (
            <div className="form-hint">
              X는 로그인 세션 설정에서 위험 안내에 동의하고 로그인해야 글을 불러옵니다.
            </div>
          )}
          <input
            type="text"
            placeholder="표시 이름 (선택)"
            value={newBoardName}
            onChange={(e) => setNewBoardName(e.target.value)}
          />
          {newSource === 'dcinside' && (
            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={newIsMinor}
                onChange={(e) => setNewIsMinor(e.target.checked)}
              />
              <span>마이너/미니 갤러리</span>
            </label>
          )}
          <button type="submit" className="primary-btn full">
            <Plus size={14} /> 추가
          </button>
          {storageError && <div className="form-error">{storageError}</div>}
        </form>
      </aside>

      {/* 중앙: 통합 피드 목록 */}
      <main className="feed-pane">
        <div className="feed-toolbar">
          {!snsOnlyTarget && (
            <div className="filter-pills mode-pills" role="tablist" aria-label="글 분류">
              <button
                type="button"
                role="tab"
                aria-selected={!conceptOnly}
                className={`pill-btn ${!conceptOnly ? 'active' : ''}`}
                onClick={() => {
                  setConceptOnly(false);
                  setPage(1);
                }}
              >
                전체글
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={conceptOnly}
                className={`pill-btn ${conceptOnly ? 'active' : ''}`}
                onClick={() => {
                  setConceptOnly(true);
                  setPage(1);
                }}
              >
                개념글
              </button>
            </div>
          )}

          <div className="filter-pills">
            {(['all', ...availableSources] as Array<'all' | SourceSite>).map(
              (src) => (
              <button
                key={src}
                type="button"
                className={`pill-btn ${sourceFilter === src ? 'active' : ''}`}
                onClick={() => {
                  setSourceFilter(src);
                  setPage(1);
                }}
              >
                {src === 'all' ? '전체' : SOURCE_SHORT_LABELS[src]}
              </button>
            ))}
          </div>

          <div className="search-wrap">
            <Search size={14} />
            <input
              type="text"
              placeholder="제목 검색"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
            />
          </div>

          <button
            type="button"
            className="icon-btn"
            onClick={() => refetch()}
            title="새로고침"
          >
            <RefreshCw size={15} className={isFetching ? 'spin' : ''} />
          </button>

          <button
            type="button"
            className="icon-btn"
            onClick={() => setSessionModalOpen(true)}
            title="세션 설정"
          >
            <Settings size={15} />
          </button>
        </div>

        {showUpdate && updateInfo && (
          <div className="update-banner">
            <div className="update-banner-info">
              <Download size={15} />
              <span>
                새 버전 <strong>v{updateInfo.latestVersion}</strong>이 있습니다.
                <span className="update-current"> (현재 v{updateInfo.currentVersion})</span>
              </span>
            </div>
            <div className="update-banner-actions">
              <button
                type="button"
                className="primary-btn"
                onClick={() => openUpdate(updateInfo)}
                title={updateInfo.downloadUrl ?? updateInfo.releaseUrl}
              >
                <Download size={14} /> 업데이트
              </button>
              <button
                type="button"
                className="ghost-btn"
                onClick={() => dismissUpdate(updateInfo.latestVersion)}
              >
                나중에
              </button>
            </div>
          </div>
        )}

        {(activeArcaBoard || activeDcBoard) && categoryTabs.length > 0 && (
          <div
            className="category-tabs"
            role="tablist"
            aria-label={
              activeArcaBoard
                ? '아카라이브 채널 카테고리'
                : 'DCInside 갤러리 말머리'
            }
          >
            <button
              type="button"
              role="tab"
              aria-selected={categoryId === ''}
              className={`pill-btn ${categoryId === '' ? 'active' : ''}`}
              onClick={() => {
                setCategoryId('');
                setPage(1);
              }}
            >
              전체
            </button>
            {categoryTabs.map((category) => (
              <button
                key={category.id}
                type="button"
                role="tab"
                aria-selected={categoryId === category.id}
                className={`pill-btn ${categoryId === category.id ? 'active' : ''}`}
                title={category.id}
                onClick={() => {
                  setCategoryId(category.id);
                  setPage(1);
                }}
              >
                {category.name}
              </button>
            ))}
          </div>
        )}

        {postsError && posts.length === 0 && (
          <div className="feed-error">
            <AlertTriangle size={15} />
            <span>
              {postsError instanceof Error
                ? postsError.message
                : String(postsError)}
            </span>
          </div>
        )}

        {!isFetching && !postsError && posts.length === 0 && (
          <div className="feed-empty">
            {activeBoardId === 'SNS' && targetBoards.length === 0
              ? '구독한 SNS 계정이 없습니다. 왼쪽에서 Bluesky/Mastodon/X 계정을 추가하세요.'
              : activeCategoryId
                ? activeDcBoard
                  ? '선택한 말머리에 표시할 글이 없습니다.'
                  : '선택한 카테고리에 표시할 글이 없습니다. 로그인이 필요한 카테고리일 수 있습니다.'
                : '표시할 글이 없습니다.'}
          </div>
        )}

        <div className="post-list">
          {posts.map((post) => {
            const active =
              selectedPost?.source === post.source &&
              selectedPost?.id === post.id;
            return (
              <button
                key={`${post.source}-${post.boardId}-${post.id}`}
                type="button"
                className={`post-row ${active ? 'selected' : ''}`}
                onClick={() => loadPostDetail(post)}
              >
                <div className="post-row-top">
                  <span className={`badge source-${post.source}`}>
                    {SOURCE_SHORT_LABELS[post.source]}
                  </span>
                  <span className="board-mini">{post.boardName}</span>
                  <span className="time-mini">{post.createdAt}</span>
                </div>
                <div className="post-title-line">
                  <span className="post-title">{post.title}</span>
                  {post.commentCount > 0 && (
                    <span className="cmt-count">[{post.commentCount}]</span>
                  )}
                </div>
                <div className="post-row-bottom">
                  <span>{post.author}</span>
                  <span>추천 {post.recommendCount}</span>
                </div>
              </button>
            );
          })}
        </div>

        <div className="pagination">
          <button
            type="button"
            disabled={page <= 1}
            onClick={() => setPage((p) => Math.max(1, p - 1))}
          >
            이전
          </button>
          <span>{page} 페이지</span>
          <button type="button" onClick={() => setPage((p) => p + 1)}>
            다음
          </button>
        </div>
      </main>

      {/* 우측: 본문 직접 렌더러 + 제목 하단 원문 링크 */}
      <ReaderPane
        selectedPost={selectedPost}
        detail={detail}
        loading={detailLoading}
        error={detailError}
        onRetry={() => selectedPost && loadPostDetail(selectedPost)}
        onCommentsUpdated={(comments) =>
          setDetail((prev) => (prev ? { ...prev, comments } : prev))
        }
      />

      <SessionModal
        open={sessionModalOpen}
        onClose={() => {
          setSessionModalOpen(false);
          setSessionError(null);
        }}
        sessions={sessions}
        onSessionsChange={(next) => {
          setSessions(next);
          setSessionError(null);
        }}
        onResetComplete={handleResetComplete}
        externalError={sessionError}
      />
    </div>
  );
};

export const App: React.FC = () => (
  <QueryClientProvider client={queryClient}>
    <HubWorkspace />
  </QueryClientProvider>
);

export default App;
