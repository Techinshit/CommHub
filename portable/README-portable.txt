CommHub Portable
================

CommHub를 설치하지 않고 폴더째 휴대해서 실행하는 버전입니다.
모든 설정과 로그인 세션 데이터는 이 폴더 안의 `app-data` 폴더에 저장됩니다.
앱을 껐다 켜도 구독 목록(DCInside/아카라이브/Bluesky/Mastodon/X)이 유지됩니다.
`README.txt`와 `.commhub-portable` 파일은 포터블 폴더 판별에 사용되므로 삭제하지 마세요.
Bluesky/Mastodon 공개 계정의 글은 로그인 없이 왼쪽에서 계정을 추가해 볼 수 있습니다.
X(트위터) 글은 왼쪽 `로그인 세션`에서 위험 안내에 동의하고 로그인한 뒤 구독 계정을 추가해야 합니다.
X 로그인 쿠키는 app-data가 아니라 운영체제 키체인에 저장되며, `X 사용 중지` 시 삭제됩니다.
실행 위치가 읽기 전용(예: macOS App Translocation)이면 자동으로 사용자 데이터 폴더에 저장됩니다.
로그인 세션 창 아래의 `초기화` 버튼으로 구독·세션·쿠키·동의 정보·키체인 기록을 모두 삭제할 수 있습니다.
새 버전이 있으면 피드 상단에 업데이트 알림과 `업데이트` 버튼이 표시됩니다.

Windows
-------
- `CommHub.exe`를 더블클릭하면 바로 실행됩니다.
- Windows 10/11의 WebView2 Runtime이 필요합니다. (Windows 11에는 기본 포함)
- 처음 실행하면 `CommHub.exe` 옆에 `app-data` 폴더가 자동으로 생성됩니다.
- 다른 폴더로 이동할 때는 이 폴더 전체를 함께 옮기세요.

macOS
-----
- `CommHub.app`을 더블클릭하면 실행됩니다.
- 이 앱은 Apple Developer ID로 공증(notarization)되지 않은 ad-hoc 서명 앱입니다.
  macOS Sequoia(15) 이후에서는 우클릭 > 열기로 Gatekeeper 경고를 우회할 수 없습니다.
- 처음 실행 시 "'CommHub'을(를) 열지 않음" 경고가 나오면:
  1. 경고 창에서 "완료"를 클릭합니다. (휴지통으로 이동을 누르지 마세요)
  2. 시스템 설정 > 개인정보 보호 및 보안 > 보안 섹션으로 이동합니다.
  3. "CommHub" 항목 옆의 "확인 없이 열기"(Open Anyway)를 클릭하고 암호를 입력합니다.
  4. 다시 열기 확인 창이 나오면 "열기"를 클릭합니다.
  (Open Anyway 버튼은 차단 시도 후 약 1시간 동안만 표시됩니다. 없으면 앱을 다시
   한 번 실행한 뒤 즉시 시스템 설정으로 이동하세요.)
- 또는 터미널에서 아래 명령으로 격리 속성을 제거한 뒤 실행할 수도 있습니다.
    xattr -dr com.apple.quarantine /path/to/CommHub.app
- 처음 실행하면 `CommHub.app` 옆에 `app-data` 폴더가 자동으로 생성됩니다.
- 압축을 푼 폴더를 그대로 유지한 채 실행하세요. 앱이 읽기 전용 위치(예: macOS App Translocation)에서 실행되면
  설정과 세션은 자동으로 사용자 폴더의 쓰기 가능한 위치에 저장됩니다.
- X(트위터) 로그인 쿠키는 app-data가 아니라 운영체제 키체인에 저장됩니다.

라이선스
--------
이 프로그램은 PolyForm Noncommercial License 1.0.0에 따라 배포됩니다.
상업적 사용은 허용되지 않습니다. 자세한 내용은 동봉된 LICENSE 파일을 확인하세요.

Copyright (c) 2026 Techinshit (https://github.com/Techinshit)
