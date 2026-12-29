# CommHub (로컬/개인용 Tauri 통합 커뮤니티 뷰어)

## 실행 방법
```bash
npm install
npx tauri dev
```

## 구현된 핵심 구조
1. **구독 갤/채널 관리 (`src/App.tsx`, `subscriptions.json`)**: DCInside(정규/마이너/미니) 및 아카라이브 채널 추가·삭제·통합 피드 필터링.
2. **격리된 동시 세션 (`src-tauri/src/sessions.rs`, `src/components/SessionModal.tsx`)**: 별도 로그인 WebView 창에서 캡차·2차 인증을 완료한 뒤 DCInside/아카라이브 쿠키는 `sessions.json`에 분리 저장하고, X 로그인 쿠키는 OS 키체인에만 저장.
3. **본문 직접 렌더링 (`src/components/ReaderPane.tsx`, `src-tauri/src/adapters.rs`)**: Rust에서 HTML 파싱 후 프론트엔드에서 `DOMPurify`로 정제해 렌더하며, `Referer` 차단을 피하기 위해 `proxy_image_data_url`로 이미지를 Data URL 변환. DCInside는 공식 앱 API(`src-tauri/src/dc_app.rs`)로 목록·본문·댓글을 읽어 웹 페이지 차단과 무관하게 동작합니다.
4. **제목 하단 원문 링크 (`src/components/ReaderPane.tsx`)**: 글 선택 시 제목 바로 아래 `.original-link-bar`에 원문 이동 링크와 URL 복사 버튼 고정 배치.

## SNS 계정 구독 (Bluesky / Mastodon)
- 왼쪽의 `갤/채널 · SNS 계정 추가`에서 소스를 선택하고 계정을 입력합니다.
  - Bluesky: 핸들 (예: `alice.bsky.social`)
  - Mastodon: `@user@instance` 형식 (예: `@Gargron@mastodon.social`)
- 공개 글 읽기는 **로그인이 필요 없습니다**. 추가한 계정의 글만 통합 피드와 `SNS 피드` 탭에 모아 표시합니다.
- SNS 글의 답글은 읽기 전용이며, 답글 작성·원문 이동은 글 상단의 `원문 링크로 이동`에서 진행합니다.
- 보안을 위해 SNS 본문 HTML은 텍스트로 변환하고, 미디어는 HTTPS만 직접 표시하며, Mastodon 인스턴스는 HTTPS·공인 IP 검증 후 접근합니다.

## X(트위터) 계정 구독 (선택 · 별도 동의 필요)
- X 공식 API는 무료 읽기가 불가능하므로, 사용자가 명시적으로 동의한 경우에만 로그인 웹 세션 쿠키(`auth_token`, `ct0`)로 X 내부 GraphQL을 읽습니다.
- 왼쪽 `로그인 세션`에서 X 위험 안내(이용약관 위반·계정 제한/정지 가능성, 로그인 만료, 내부 API 변경으로 인한 중단)를 확인하고 동의한 뒤 `X 로그인 창 열기`로 로그인합니다.
- 쿠키는 평문 파일이 아닌 OS 키체인에만 저장되며, `X 사용 중지`를 누르면 키체인 세션도 삭제됩니다. 비밀번호는 저장하지 않습니다.
- 구독한 계정의 공개 글만 통합 피드와 `SNS 피드` 탭에 표시하며, 글 작성·좋아요·리트윗·DM 등은 하지 않습니다.
- X 계정은 왼쪽에서 `X (트위터)` 소스를 선택하고 `@` 없이 아이디(예: `elonmusk`)를 입력해 추가합니다.

## 앱 초기화 · 업데이트 알림
- 왼쪽 `로그인 세션` 창 맨 아래의 `초기화` 버튼으로 구독 목록, 로그인 세션·쿠키, X 동의 정보, OS 키체인의 X 쿠키, 웹뷰 쿠키·로컬 저장소·캐시를 한 번에 삭제합니다.
- 앱을 시작할 때 GitHub 최신 릴리즈를 확인해 새 버전이 있으면 피드 상단에 업데이트 알림을 표시하며, `업데이트` 버튼으로 OS에 맞는 포터블 압축 파일(또는 릴리즈 페이지)을 엽니다.

## 포터블 빌드
```bash
node portable/build-portable.mjs all
```
- 결과물: `portable/dist/CommHub-Portable-<version>-windows-x64.zip`, `portable/dist/CommHub-Portable-<version>-macos-universal.zip`
- 포터블 앱은 실행 파일/`CommHub.app` 옆의 `app-data/`에 설정·세션 데이터를 저장하며, 앱을 껐다 켜도 구독 목록이 유지됩니다. 읽기 전용 위치에서 실행되면 자동으로 사용자 데이터 폴더로 전환됩니다.
- 자세한 사용법은 [`portable/README.md`](./portable/README.md)를 참고하세요.

## 라이선스
이 프로젝트는 [PolyForm Noncommercial License 1.0.0](./LICENSE)에 따라 배포됩니다. 비상업적 목적에 한해 사용·수정·배포할 수 있으며, 상업적 사용은 허용되지 않습니다.

Copyright (c) 2026 Techinshit (https://github.com/Techinshit)
