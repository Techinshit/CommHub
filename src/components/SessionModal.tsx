import React, { useEffect, useState } from 'react';
import { CheckCircle2, LogIn, Trash2, X, ShieldCheck } from 'lucide-react';
import type { SessionStatus } from '../types';
import { commHubApi } from '../api/commHub';

type SessionSource = 'dcinside' | 'arcalive';

interface SessionModalProps {
  open: boolean;
  onClose: () => void;
  sessions: SessionStatus;
  onSessionsChange: (next: SessionStatus) => void;
}

export const SessionModal: React.FC<SessionModalProps> = ({
  open,
  onClose,
  sessions,
  onSessionsChange,
}) => {
  const [busy, setBusy] = useState<SessionSource | null>(null);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    commHubApi
      .getSessionStatus()
      .then(onSessionsChange)
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  if (!open) return null;

  const handleOpenLogin = async (source: SessionSource) => {
    setBusy(source);
    setMessage(null);
    try {
      await commHubApi.openLoginWindow(source);
      setMessage(
        `${source === 'dcinside' ? 'DCInside' : '아카라이브'} 로그인 창을 열었습니다. 로그인을 마치면 쿠키가 자동 저장되며, 저장되지 않으면 [쿠키 가져오기]를 누르세요.`,
      );
    } catch (e) {
      setMessage(`로그인 창 오류: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleCapture = async (source: SessionSource) => {
    setBusy(source);
    setMessage(null);
    try {
      const next = await commHubApi.captureAndSaveCookies(source);
      onSessionsChange(next);
      setMessage(
        `${source === 'dcinside' ? 'DCInside' : '아카라이브'} 세션 쿠키를 저장했습니다.`,
      );
    } catch (e) {
      setMessage(`쿠키 저장 실패: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleClear = async (source: SessionSource) => {
    setBusy(source);
    setMessage(null);
    try {
      const next = await commHubApi.clearSession(source);
      onSessionsChange(next);
      setMessage('세션을 초기화했습니다.');
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div className="modal-title-row">
            <ShieldCheck size={18} />
            <h2>동시 세션 관리 (로컬 쿠키 격리)</h2>
          </div>
          <button type="button" className="icon-btn" onClick={onClose}>
            <X size={18} />
          </button>
        </div>

        <p className="modal-desc">
          각 사이트의 로그인 창에서 캡차·2차 인증까지 직접 완료한 뒤 쿠키만 로컬
          세션 저장소에 격리 저장합니다. 비밀번호는 앱에 저장되지 않습니다.
        </p>

        <div className="session-grid">
          {(['dcinside', 'arcalive'] as SessionSource[]).map((source) => {
            const st = sessions[source];
            const label = source === 'dcinside' ? 'DCInside' : '아카라이브';
            return (
              <div key={source} className="session-card">
                <div className="session-card-head">
                  <strong>{label}</strong>
                  <span className={`pill ${st.loggedIn ? 'ok' : 'off'}`}>
                    {st.loggedIn ? (
                      <>
                        <CheckCircle2 size={13} /> 활성 ({st.cookieCount}개)
                      </>
                    ) : (
                      '미연결'
                    )}
                  </span>
                </div>
                <div className="session-updated">
                  최근 갱신: {st.updatedAt ?? '없음'}
                </div>
                <div className="session-actions">
                  <button
                    type="button"
                    className="primary-btn"
                    disabled={busy === source}
                    onClick={() => handleOpenLogin(source)}
                  >
                    <LogIn size={14} /> 로그인 창 열기
                  </button>
                  <button
                    type="button"
                    className="secondary-btn"
                    disabled={busy === source}
                    onClick={() => handleCapture(source)}
                  >
                    쿠키 가져오기
                  </button>
                  <button
                    type="button"
                    className="ghost-btn danger"
                    disabled={busy === source || !st.loggedIn}
                    onClick={() => handleClear(source)}
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>
            );
          })}
        </div>

        {message && <div className="modal-message">{message}</div>}
      </div>
    </div>
  );
};
