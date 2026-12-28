import React, { useEffect, useState } from 'react';
import { ExternalLink, RefreshCw, AlertTriangle, Link2 } from 'lucide-react';
import type { Comment, PostDetail, PostSummary } from '../types';
import { commHubApi } from '../api/commHub';
import { SOURCE_FULL_LABELS } from '../lib/sources';
import { CommentSection } from './CommentSection';
import { ProxiedHtml } from './ProxiedHtml';

interface ReaderPaneProps {
  selectedPost: PostSummary | null;
  detail: PostDetail | null;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  onCommentsUpdated: (comments: Comment[]) => void;
}

export const ReaderPane: React.FC<ReaderPaneProps> = ({
  selectedPost,
  detail,
  loading,
  error,
  onRetry,
  onCommentsUpdated,
}) => {
  const [copied, setCopied] = useState(false);
  const [linkError, setLinkError] = useState<string | null>(null);

  useEffect(() => {
    setLinkError(null);
  }, [detail?.id]);

  if (!selectedPost) {
    return (
      <section className="reader-pane empty">
        <div className="empty-box">
          <p className="empty-title">읽을 글을 선택하세요</p>
          <p className="empty-sub">
            왼쪽 통합 피드에서 글을 클릭하면 원문 이동 대신 본문을 바로 불러옵니다.
          </p>
        </div>
      </section>
    );
  }

  const active = detail ?? selectedPost;

  const openOriginal = async () => {
    setLinkError(null);
    try {
      await commHubApi.openExternalUrl(active.originalUrl);
    } catch (e) {
      setLinkError(`원문 링크를 열지 못했습니다: ${String(e)}`);
    }
  };

  const handleCopyUrl = async () => {
    await navigator.clipboard.writeText(active.originalUrl);
    setCopied(true);
    setTimeout(() => setCopied(false), 1500);
  };

  return (
    <section className="reader-pane">
      <header className="reader-header">
        <div className="reader-meta-top">
          <span className={`badge source-${active.source}`}>
            {SOURCE_FULL_LABELS[active.source]}
          </span>
          <span className="board-label">{active.boardName}</span>
          <span className="meta-item">작성자 {active.author}</span>
          <span className="meta-item">{active.createdAt}</span>
        </div>

        <h1 className="reader-title">{active.title}</h1>

        {/* 요구사항 4: 글 클릭 시 제목 하단에 원문 링크 바 배치 */}
        <div className="original-link-bar">
          <button
            type="button"
            className="original-link-btn"
            onClick={openOriginal}
          >
            <ExternalLink size={15} />
            <span>원문 링크로 이동</span>
            <span className="original-url-preview">{active.originalUrl}</span>
          </button>
          <button
            type="button"
            className="ghost-btn"
            onClick={handleCopyUrl}
            title="원문 URL 복사"
          >
            <Link2 size={14} />
            <span>{copied ? '복사됨' : 'URL 복사'}</span>
          </button>
        </div>
        {linkError && <div className="link-error">{linkError}</div>}
      </header>

      <div className="reader-body">
        {loading && (
          <div className="status-box">
            <RefreshCw size={18} className="spin" />
            <span>본문을 불러오는 중...</span>
          </div>
        )}

        {!loading && error && (
          <div className="status-box error">
            <AlertTriangle size={18} />
            <div>
              <p>본문 파싱 또는 세션 확인에 실패했습니다: {error}</p>
              <div className="status-actions">
                <button type="button" className="primary-btn" onClick={onRetry}>
                  다시 시도
                </button>
                <button
                  type="button"
                  className="secondary-btn"
                  onClick={openOriginal}
                >
                  원문에서 직접 열기
                </button>
              </div>
            </div>
          </div>
        )}

        {!loading && !error && detail && (
          <div className="detail-content">
            <ProxiedHtml
              html={detail.contentHtml}
              source={detail.source}
              className="post-content"
            />
            <CommentSection
              detail={detail}
              onCommentsUpdated={onCommentsUpdated}
            />
          </div>
        )}
      </div>
    </section>
  );
};
