import React, { useEffect, useRef, useState } from 'react';
import { ChevronLeft, Send, Smile, X } from 'lucide-react';
import type {
  ArcaEmoticon,
  ArcaEmoticonSet,
  Comment,
  DcDccon,
  DcDcconTab,
  PostDetail,
  SourceSite,
} from '../types';
import { commHubApi } from '../api/commHub';
import { isSnsSource } from '../lib/sources';
import { ProxiedHtml } from './ProxiedHtml';

interface CommentSectionProps {
  detail: PostDetail;
  onCommentsUpdated: (comments: Comment[]) => void;
}

/** 픽커 썸네일은 원본 사이트 Referer가 필요하므로 기존 이미지 프록시를 재사용한다. */
function useProxiedImages(urls: string[], source: SourceSite) {
  const [images, setImages] = useState<Record<string, string>>({});
  const key = urls.join('|');

  useEffect(() => {
    if (urls.length === 0 || isSnsSource(source)) return;
    const proxySource: 'dcinside' | 'arcalive' = source;
    let cancelled = false;

    (async () => {
      for (const url of urls.slice(0, 120)) {
        if (cancelled) return;
        if (!url) continue;
        try {
          const dataUrl = await commHubApi.proxyImageDataUrl(proxySource, url);
          if (cancelled) return;
          setImages((prev) => (prev[url] ? prev : { ...prev, [url]: dataUrl }));
        } catch {
          // 개별 이미지 실패는 무시하고 나머지를 계속 불러온다.
        }
      }
    })();

    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, source]);

  return images;
}

export const CommentSection: React.FC<CommentSectionProps> = ({
  detail,
  onCommentsUpdated,
}) => {
  const [memo, setMemo] = useState('');
  const [nickname, setNickname] = useState('');
  const [password, setPassword] = useState('');
  const [posting, setPosting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const [dcconOpen, setDcconOpen] = useState(false);
  const [dccons, setDccons] = useState<DcDccon[]>([]);
  const [dcconTabs, setDcconTabs] = useState<DcDcconTab[]>([]);
  const [activeDcconTabId, setActiveDcconTabId] = useState('');
  const [dcconLoaded, setDcconLoaded] = useState(false);
  const [dcconLoading, setDcconLoading] = useState(false);
  const [dcconError, setDcconError] = useState<string | null>(null);
  const [selectedDccon, setSelectedDccon] = useState<DcDccon | null>(null);
  const dcconRequestRef = useRef(0);

  const [emoticonOpen, setEmoticonOpen] = useState(false);
  const [emoticonSets, setEmoticonSets] = useState<ArcaEmoticonSet[]>([]);
  const [activeSet, setActiveSet] = useState<ArcaEmoticonSet | null>(null);
  const [emoticons, setEmoticons] = useState<ArcaEmoticon[]>([]);
  const [selectedEmoticon, setSelectedEmoticon] = useState<{
    setId: number;
    item: ArcaEmoticon;
  } | null>(null);
  const [emoticonError, setEmoticonError] = useState<string | null>(null);
  const [emoticonLoading, setEmoticonLoading] = useState(false);

  const dcconImages = useProxiedImages(
    [
      ...dcconTabs.map((tab) => tab.thumbnail),
      ...dccons.map((dccon) => dccon.imageUrl),
    ].filter(Boolean),
    detail.source,
  );
  const setImages = useProxiedImages(
    emoticonSets.map((set) => set.thumbnail),
    detail.source,
  );
  const emoticonImages = useProxiedImages(
    emoticons.map((emoticon) => emoticon.imageUrl),
    detail.source,
  );
  const pickedImages = useProxiedImages(
    [
      selectedDccon?.imageUrl ?? '',
      selectedEmoticon?.item.imageUrl ?? '',
    ].filter(Boolean),
    detail.source,
  );

  useEffect(() => {
    setMemo('');
    setError(null);
    setNotice(null);
    setDcconOpen(false);
    setDccons([]);
    setDcconTabs([]);
    setActiveDcconTabId('');
    setDcconLoaded(false);
    setDcconLoading(false);
    setSelectedDccon(null);
    setDcconError(null);
    dcconRequestRef.current += 1;
    setEmoticonOpen(false);
    setActiveSet(null);
    setEmoticons([]);
    setSelectedEmoticon(null);
    setEmoticonError(null);
  }, [detail.id]);

  const loadDcconCatalog = async (categoryId?: string) => {
    const requestId = ++dcconRequestRef.current;
    setDcconLoading(true);
    setDcconError(null);
    try {
      const catalog = await commHubApi.listDcDcconCatalog(
        detail.boardId,
        categoryId,
      );
      if (requestId !== dcconRequestRef.current) return;
      setDcconTabs(catalog.tabs);
      setActiveDcconTabId(catalog.activeTabId);
      setDccons(catalog.items);
      setDcconLoaded(true);
    } catch (e) {
      if (requestId !== dcconRequestRef.current) return;
      setDcconError(String(e));
    } finally {
      if (requestId === dcconRequestRef.current) {
        setDcconLoading(false);
      }
    }
  };

  const toggleDccon = () => {
    const next = !dcconOpen;
    setDcconOpen(next);
    setEmoticonOpen(false);
    if (!next || dcconLoaded || dcconLoading) return;
    void loadDcconCatalog();
  };

  const selectDcconTab = (tab: DcDcconTab) => {
    if (dcconLoading || tab.id === activeDcconTabId) return;
    setActiveDcconTabId(tab.id);
    setDccons([]);
    void loadDcconCatalog(tab.id);
  };

  const toggleEmoticon = async () => {
    const next = !emoticonOpen;
    setEmoticonOpen(next);
    setDcconOpen(false);
    if (!next || emoticonSets.length > 0) return;

    setEmoticonError(null);
    setEmoticonLoading(true);
    try {
      setEmoticonSets(await commHubApi.listArcaEmoticonSets());
    } catch (e) {
      setEmoticonError(String(e));
    } finally {
      setEmoticonLoading(false);
    }
  };

  const openEmoticonSet = async (set: ArcaEmoticonSet) => {
    setActiveSet(set);
    setEmoticons([]);
    setEmoticonError(null);
    setEmoticonLoading(true);
    try {
      setEmoticons(await commHubApi.listArcaEmoticons(set.id));
    } catch (e) {
      setEmoticonError(String(e));
    } finally {
      setEmoticonLoading(false);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (posting) return;
    const source = detail.source;
    if (isSnsSource(source)) return;

    const hasAttachment = Boolean(selectedDccon || selectedEmoticon);
    if (!memo.trim() && !hasAttachment) return;

    setPosting(true);
    setError(null);
    setNotice(null);
    try {
      const comments = await commHubApi.postComment(
        source,
        detail.boardId,
        detail.id,
        memo.trim(),
        nickname.trim(),
        password,
        selectedDccon
          ? {
              packageIdx: selectedDccon.packageIdx,
              detailIdx: selectedDccon.detailIdx,
            }
          : null,
        selectedEmoticon
          ? {
              setId: selectedEmoticon.setId,
              itemId: selectedEmoticon.item.id,
            }
          : null,
      );
      onCommentsUpdated(comments);
      setMemo('');
      setSelectedDccon(null);
      setSelectedEmoticon(null);
      setNotice('댓글을 등록했습니다.');
    } catch (e) {
      setError(String(e));
    } finally {
      setPosting(false);
    }
  };

  const canSubmit =
    !posting && (memo.trim().length > 0 || selectedDccon !== null || selectedEmoticon !== null);

  return (
    <section className="comments-section">
      <div className="comments-head">
        <h3>{isSnsSource(detail.source) ? '답글' : '댓글'}</h3>
        <span className="comments-count">
          {detail.commentCount || detail.comments.length}
        </span>
      </div>

      {detail.comments.length === 0 ? (
        <p className="comments-empty">
          {isSnsSource(detail.source)
            ? '표시할 답글이 없습니다.'
            : '표시할 댓글이 없습니다.'}
        </p>
      ) : (
        <ul className="comment-list">
          {detail.comments.map((comment, index) => (
            <li
              key={comment.id || `${index}-${comment.author}-${comment.createdAt}`}
              className={`comment-item depth-${Math.min(comment.depth, 2)}`}
            >
              <div className="comment-meta">
                <span className="comment-author">{comment.author}</span>
                <span className="comment-date">{comment.createdAt}</span>
              </div>
              <ProxiedHtml
                className="comment-body"
                html={comment.contentHtml}
                source={detail.source}
              />
            </li>
          ))}
        </ul>
      )}

      {isSnsSource(detail.source) ? (
        <p className="comments-empty">
          SNS 글의 답글은 읽기 전용으로 표시됩니다. 답글 작성은 원문에서 해주세요.
        </p>
      ) : (
      <form className="comment-form" onSubmit={handleSubmit}>
        <textarea
          value={memo}
          onChange={(e) => setMemo(e.target.value)}
          placeholder={
            detail.source === 'dcinside'
              ? '댓글을 입력하세요 (최대 200자)'
              : '댓글을 입력하세요'
          }
          maxLength={detail.source === 'dcinside' ? 200 : undefined}
          rows={3}
        />

        {(selectedDccon || selectedEmoticon) && (
          <div className="picked-row">
            {selectedDccon && (
              <span className="picked-chip">
                {pickedImages[selectedDccon.imageUrl] && (
                  <img
                    src={pickedImages[selectedDccon.imageUrl]}
                    alt={selectedDccon.alt}
                  />
                )}
                <span>디시콘</span>
                <button
                  type="button"
                  onClick={() => setSelectedDccon(null)}
                  title="첨부 해제"
                >
                  <X size={12} />
                </button>
              </span>
            )}
            {selectedEmoticon && (
              <span className="picked-chip">
                {pickedImages[selectedEmoticon.item.imageUrl] && (
                  <img
                    src={pickedImages[selectedEmoticon.item.imageUrl]}
                    alt="아카콘"
                  />
                )}
                <span>아카콘</span>
                <button
                  type="button"
                  onClick={() => setSelectedEmoticon(null)}
                  title="첨부 해제"
                >
                  <X size={12} />
                </button>
              </span>
            )}
          </div>
        )}

        <div className="comment-tools">
          <button
            type="button"
            className="ghost-btn"
            onClick={
              detail.source === 'dcinside' ? toggleDccon : toggleEmoticon
            }
          >
            <Smile size={14} />
            {detail.source === 'dcinside' ? '디시콘' : '아카콘'}
          </button>
        </div>

        {dcconOpen && (
          <div className="dccon-panel">
            {dcconTabs.length > 0 && (
              <div className="dccon-tabs" role="tablist" aria-label="디시콘 분류">
                {dcconTabs.map((tab) => (
                  <button
                    key={tab.id}
                    type="button"
                    role="tab"
                    aria-selected={tab.id === activeDcconTabId}
                    className={`dccon-tab ${
                      tab.id === activeDcconTabId ? 'on' : ''
                    }`}
                    title={tab.title}
                    disabled={dcconLoading && tab.id !== activeDcconTabId}
                    onClick={() => selectDcconTab(tab)}
                  >
                    {tab.thumbnail && dcconImages[tab.thumbnail] && (
                      <img src={dcconImages[tab.thumbnail]} alt="" />
                    )}
                    <span>{tab.title}</span>
                  </button>
                ))}
              </div>
            )}
            {dcconError && <div className="comment-error">{dcconError}</div>}
            {dcconLoading && (
              <span className="picker-hint">디시콘 불러오는 중...</span>
            )}
            {!dcconLoading && !dcconError && dcconLoaded && dccons.length === 0 && (
              <span className="picker-hint">
                이 분류에 표시할 디시콘이 없습니다.
              </span>
            )}
            <div className="dccon-grid">
              {dccons.map((dccon) => (
                <button
                  key={`${dccon.packageIdx}-${dccon.detailIdx}`}
                  type="button"
                  className={`dccon-cell ${
                    selectedDccon?.detailIdx === dccon.detailIdx &&
                    selectedDccon?.packageIdx === dccon.packageIdx
                      ? 'on'
                      : ''
                  }`}
                  title={dccon.alt}
                  onClick={() =>
                    setSelectedDccon((prev) =>
                      prev?.detailIdx === dccon.detailIdx &&
                      prev?.packageIdx === dccon.packageIdx
                        ? null
                        : dccon,
                    )
                  }
                >
                  {dcconImages[dccon.imageUrl] ? (
                    <img src={dcconImages[dccon.imageUrl]} alt={dccon.alt} />
                  ) : (
                    <span className="img-placeholder" />
                  )}
                </button>
              ))}
            </div>
          </div>
        )}

        {emoticonOpen && (
          <div className="dccon-panel">
            {activeSet ? (
              <>
                <div className="picker-head">
                  <button
                    type="button"
                    className="ghost-btn"
                    onClick={() => {
                      setActiveSet(null);
                      setEmoticons([]);
                    }}
                  >
                    <ChevronLeft size={14} /> 세트
                  </button>
                  <span>{activeSet.title}</span>
                </div>
                <div className="dccon-grid">
                  {emoticons.map((emoticon) => (
                    <button
                      key={emoticon.id}
                      type="button"
                      className={`dccon-cell ${
                        selectedEmoticon?.item.id === emoticon.id ? 'on' : ''
                      }`}
                      onClick={() =>
                        setSelectedEmoticon((prev) =>
                          prev?.item.id === emoticon.id
                            ? null
                            : { setId: activeSet.id, item: emoticon },
                        )
                      }
                    >
                      {emoticonImages[emoticon.imageUrl] ? (
                        <img
                          src={emoticonImages[emoticon.imageUrl]}
                          alt="아카콘"
                        />
                      ) : (
                        <span className="img-placeholder" />
                      )}
                    </button>
                  ))}
                </div>
              </>
            ) : (
              <div className="dccon-grid">
                {emoticonSets.map((set) => (
                  <button
                    key={set.id}
                    type="button"
                    className="dccon-cell set-cell"
                    title={set.title}
                    onClick={() => openEmoticonSet(set)}
                  >
                    {setImages[set.thumbnail] ? (
                      <img src={setImages[set.thumbnail]} alt={set.title} />
                    ) : (
                      <span className="img-placeholder" />
                    )}
                    <span className="set-title">{set.title}</span>
                  </button>
                ))}
              </div>
            )}
            {emoticonError && (
              <div className="comment-error">{emoticonError}</div>
            )}
            {emoticonLoading && (
              <span className="picker-hint">불러오는 중...</span>
            )}
          </div>
        )}

        <div className="comment-form-row">
          <input
            type="text"
            value={nickname}
            onChange={(e) => setNickname(e.target.value)}
            placeholder="닉네임 (비로그인 시)"
            maxLength={10}
          />
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            placeholder="비밀번호 (비로그인 시)"
            maxLength={20}
          />
          <button type="submit" className="primary-btn" disabled={!canSubmit}>
            <Send size={14} />
            {posting ? '등록 중...' : '댓글 등록'}
          </button>
        </div>

        {error && <div className="comment-error">{error}</div>}
        {notice && <div className="comment-notice">{notice}</div>}
      </form>
      )}
    </section>
  );
};
