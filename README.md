# CommHub (로컬/개인용 Tauri 통합 커뮤니티 뷰어)

## 실행 방법
```bash
npm install
npx tauri dev
```

## 구현된 핵심 구조
1. **구독 갤/채널 관리 (`src/App.tsx`, `subscriptions.json`)**: DCInside(정규/마이너/미니) 및 아카라이브 채널 추가·삭제·통합 피드 필터링.
2. **격리된 동시 세션 (`src-tauri/src/sessions.rs`, `src/components/SessionModal.tsx`)**: 별도 로그인 WebView 창에서 캡차·2차 인증을 완료한 뒤 사이트별 쿠키를 `sessions.json`에 분리 저장.
3. **본문 직접 렌더링 (`src/components/ReaderPane.tsx`, `src-tauri/src/adapters.rs`)**: Rust에서 HTML 파싱 후 프론트엔드에서 `DOMPurify`로 정제해 렌더하며, `Referer` 차단을 피하기 위해 `proxy_image_data_url`로 이미지를 Data URL 변환.
4. **제목 하단 원문 링크 (`src/components/ReaderPane.tsx`)**: 글 선택 시 제목 바로 아래 `.original-link-bar`에 원문 이동 링크와 URL 복사 버튼 고정 배치.

## 포터블 빌드
```bash
node portable/build-portable.mjs all
```
- 결과물: `portable/dist/CommHub-Portable-<version>-windows-x64.zip`, `portable/dist/CommHub-Portable-<version>-macos-universal.zip`
- 포터블 앱은 설정·세션 데이터를 실행 파일 옆 `app-data/`에 저장합니다.
- 자세한 사용법은 [`portable/README.md`](./portable/README.md)를 참고하세요.

## 라이선스
이 프로젝트는 [PolyForm Noncommercial License 1.0.0](./LICENSE)에 따라 배포됩니다. 비상업적 목적에 한해 사용·수정·배포할 수 있으며, 상업적 사용은 허용되지 않습니다.

Copyright (c) 2026 Techinshit (https://github.com/Techinshit)
