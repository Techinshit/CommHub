import React, { useEffect, useState } from 'react';
import {
  AlertTriangle,
  CheckCircle2,
  Eraser,
  LogIn,
  ShieldCheck,
  Trash2,
  X,
} from 'lucide-react';
import type { SessionStatus } from '../types';
import { commHubApi } from '../api/commHub';

type SessionSource = 'dcinside' | 'arcalive';
type LoginSource = SessionSource | 'x';
type BusyKey = LoginSource | 'x-opt' | 'reset';

interface SessionModalProps {
  open: boolean;
  onClose: () => void;
  sessions: SessionStatus;
  onSessionsChange: (next: SessionStatus) => void;
  onResetComplete: () => void;
  externalError?: string | null;
}

export const SessionModal: React.FC<SessionModalProps> = ({
  open,
  onClose,
  sessions,
  onSessionsChange,
  onResetComplete,
  externalError,
}) => {
  const [busy, setBusy] = useState<BusyKey | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const [consentChecked, setConsentChecked] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const [confirmXDisable, setConfirmXDisable] = useState(false);

  useEffect(() => {
    if (!open) return;
    setMessage(null);
    setConfirmReset(false);
    setConfirmXDisable(false);
    commHubApi
      .getSessionStatus()
      .then(onSessionsChange)
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open]);

  if (!open) return null;

  const labelFor = (source: SessionSource) =>
    source === 'dcinside' ? 'DCInside' : '아카라이브';

  const handleOpenLogin = async (source: LoginSource) => {
    setBusy(source === 'x' ? 'x' : source);
    setMessage(null);
    try {
      await commHubApi.openLoginWindow(source);
      if (source === 'x') {
        setMessage(
          'X 로그인 창을 열었습니다. 로그인을 마치면 쿠키가 자동 저장되며, 저장되지 않으면 [쿠키 가져오기]를 누르세요.',
        );
      } else {
        setMessage(
          `${labelFor(source)} 로그인 창을 열었습니다. 로그인을 마치면 쿠키가 자동 저장되며, 저장되지 않으면 [쿠키 가져오기]를 누르세요.`,
        );
      }
    } catch (e) {
      setMessage(`로그인 창 오류: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleCapture = async (source: LoginSource) => {
    setBusy(source === 'x' ? 'x' : source);
    setMessage(null);
    try {
      const next = await commHubApi.captureAndSaveCookies(source);
      onSessionsChange(next);
      setMessage(
        source === 'x'
          ? 'X 로그인 세션을 OS 키체인에 저장했습니다.'
          : `${labelFor(source)} 세션 쿠키를 저장했습니다.`,
      );
    } catch (e) {
      setMessage(`쿠키 저장 실패: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleClear = async (source: LoginSource) => {
    setBusy(source === 'x' ? 'x' : source);
    setMessage(null);
    try {
      const next = await commHubApi.clearSession(source);
      onSessionsChange(next);
      setMessage(
        source === 'x'
          ? 'X 로그인 세션을 초기화했습니다. X 사용 동의는 유지됩니다.'
          : '세션을 초기화했습니다.',
      );
    } catch (e) {
      setMessage(`세션 초기화 실패: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleXOptIn = async () => {
    setBusy('x-opt');
    setMessage(null);
    try {
      const next = await commHubApi.setXOptIn(true);
      onSessionsChange(next);
      setMessage(
        'X 사용에 동의했습니다. 이제 [X 로그인 창 열기]로 로그인해 주세요.',
      );
    } catch (e) {
      setMessage(`X 설정 저장 실패: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleXDisable = async () => {
    setBusy('x-opt');
    setMessage(null);
    try {
      const next = await commHubApi.setXOptIn(false);
      onSessionsChange(next);
      setConsentChecked(false);
      setConfirmXDisable(false);
      setMessage('X 사용을 중지하고 저장된 X 로그인 세션을 삭제했습니다.');
    } catch (e) {
      setMessage(`X 사용 중지 실패: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const handleResetAll = async () => {
    setBusy('reset');
    setMessage(null);
    try {
      const next = await commHubApi.resetAppData();
      onSessionsChange(next);
      onResetComplete();
      setConsentChecked(false);
      setConfirmReset(false);
      setConfirmXDisable(false);
      setMessage('모든 앱 데이터와 로그인 기록을 초기화했습니다.');
    } catch (e) {
      setMessage(`초기화 실패: ${String(e)}`);
    } finally {
      setBusy(null);
    }
  };

  const x = sessions.x;
  const xError = x.error || externalError;

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <div className="modal-header">
          <div className="modal-title-row">
            <ShieldCheck size={18} />
            <h2>로그인 세션 관리</h2>
          </div>
          <button type="button" className="icon-btn" onClick={onClose}>
            <X size={18} />
          </button>
        </div>

        <p className="modal-desc">
          각 사이트의 로그인 창에서 캡차·2차 인증까지 직접 완료한 뒤 쿠키만
          격리 저장합니다. 비밀번호는 앱에 저장되지 않습니다. Bluesky/Mastodon
          공개 글은 로그인이 필요하지 않습니다.
        </p>

        <div className="session-grid">
          {(['dcinside', 'arcalive'] as SessionSource[]).map((source) => {
            const st = sessions[source];
            const label = labelFor(source);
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

        <div className="session-card x-session-card">
          <div className="session-card-head">
            <strong>X (트위터)</strong>
            <span
              className={`pill ${x.loggedIn ? 'ok' : x.optIn ? 'warn' : 'off'}`}
            >
              {x.loggedIn ? (
                <>
                  <CheckCircle2 size={13} /> 활성 ({x.cookieCount}개)
                </>
              ) : x.optIn ? (
                '동의됨 · 미로그인'
              ) : (
                '미사용'
              )}
            </span>
          </div>

          <div className="x-warning">
            <AlertTriangle size={15} />
            <div>
              <strong>X 사용 전 꼭 확인하세요</strong>
              <ul>
                <li>
                  X 공식 유료 API가 아니라 <b>로그인 웹 세션 쿠키</b>
                  로 X 내부 GraphQL을 읽습니다. 이는 X 이용약관에 위배되거나
                  계정 제한·정지로 이어질 수 있습니다.
                </li>
                <li>
                  로그인이 만료되면 다시 로그인해야 하며, X 내부 API가 바뀌면
                  글을 불러오지 못할 수 있습니다.
                </li>
                <li>
                  구독한 계정의 공개 글만 읽으며 글 작성·좋아요·리트윗·DM 등은
                  하지 않습니다.
                </li>
                <li>
                  쿠키는 평문 파일이 아닌 OS 키체인에만 저장되고, X 사용을
                  중지하면 삭제됩니다.
                </li>
              </ul>
            </div>
          </div>

          {!x.optIn ? (
            <div className="x-consent">
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={consentChecked}
                  onChange={(e) => setConsentChecked(e.target.checked)}
                />
                <span>
                  위 위험과 X 이용약관·계정 제재 가능성을 이해했으며 X 로그인
                  세션 읽기를 사용합니다.
                </span>
              </label>
              <button
                type="button"
                className="primary-btn"
                disabled={!consentChecked || busy === 'x-opt'}
                onClick={handleXOptIn}
              >
                동의하고 X 사용 시작
              </button>
            </div>
          ) : (
            <>
              <div className="session-updated">
                최근 갱신: {x.updatedAt ?? '없음'}
              </div>
              <div className="session-actions">
                <button
                  type="button"
                  className="primary-btn"
                  disabled={busy === 'x'}
                  onClick={() => handleOpenLogin('x')}
                >
                  <LogIn size={14} /> X 로그인 창 열기
                </button>
                <button
                  type="button"
                  className="secondary-btn"
                  disabled={busy === 'x'}
                  onClick={() => handleCapture('x')}
                >
                  쿠키 가져오기
                </button>
                <button
                  type="button"
                  className="ghost-btn danger"
                  disabled={busy === 'x' || !x.loggedIn}
                  onClick={() => handleClear('x')}
                  title="X 로그인 세션 초기화"
                >
                  <Trash2 size={14} />
                </button>
                <button
                  type="button"
                  className="ghost-btn danger"
                  disabled={busy === 'x-opt'}
                  onClick={() => setConfirmXDisable(true)}
                >
                  X 사용 중지
                </button>
              </div>
              {confirmXDisable && (
                <div className="inline-confirm">
                  <span>
                    X 사용을 중지하고 OS 키체인에 저장된 X 로그인 세션을
                    삭제할까요?
                  </span>
                  <div className="inline-confirm-actions">
                    <button
                      type="button"
                      className="danger-btn"
                      disabled={busy === 'x-opt'}
                      onClick={handleXDisable}
                    >
                      삭제
                    </button>
                    <button
                      type="button"
                      className="ghost-btn"
                      disabled={busy === 'x-opt'}
                      onClick={() => setConfirmXDisable(false)}
                    >
                      취소
                    </button>
                  </div>
                </div>
              )}
            </>
          )}
          {xError && <div className="modal-error">{xError}</div>}
        </div>

        <div className="reset-zone">
          {confirmReset ? (
            <div className="reset-confirm">
              <div>
                <strong>정말 모두 삭제할까요?</strong>
                <p>
                  구독 목록, 로그인 쿠키·세션, X 동의 정보, OS 키체인의 X
                  쿠키, 웹뷰 쿠키·로컬 저장소·캐시가 모두 삭제되며 되돌릴 수
                  없습니다.
                </p>
              </div>
              <div className="inline-confirm-actions">
                <button
                  type="button"
                  className="danger-btn"
                  disabled={busy === 'reset'}
                  onClick={handleResetAll}
                >
                  <Eraser size={14} />
                  {busy === 'reset' ? '초기화 중...' : '삭제'}
                </button>
                <button
                  type="button"
                  className="ghost-btn"
                  disabled={busy === 'reset'}
                  onClick={() => setConfirmReset(false)}
                >
                  취소
                </button>
              </div>
            </div>
          ) : (
            <>
              <div>
                <strong>앱 전체 초기화</strong>
                <p>
                  구독 목록, 로그인 쿠키·세션, X 동의 정보, OS 키체인, 웹뷰
                  쿠키·로컬 저장소·캐시를 한 번에 삭제합니다.
                </p>
              </div>
              <button
                type="button"
                className="danger-btn"
                disabled={busy === 'reset'}
                onClick={() => setConfirmReset(true)}
              >
                <Eraser size={14} />
                초기화
              </button>
            </>
          )}
        </div>

        {message && <div className="modal-message">{message}</div>}
      </div>
    </div>
  );
};
