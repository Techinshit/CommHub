# CommHub Portable Packaging

포터블 패키지를 만들기 위한 모듈입니다. 앱 소스는 저장소 루트의 단일 소스를 그대로 사용하고,
`portable/`에는 포터블 전용 설정과 패키징 스크립트만 둡니다.

## 산출물

`portable/dist/` 아래에 생성되며 git에는 커밋하지 않습니다.

- `CommHub-Portable-<version>-windows-x64.zip`
  - `CommHub-Portable/CommHub.exe`
- `CommHub-Portable-<version>-macos-universal.zip`
  - `CommHub-Portable/CommHub.app`

각 패키지에는 `LICENSE`, `README.txt`가 포함됩니다.

## 포터블 동작

`portable/tauri.portable.conf.json`에서 Tauri v2의 `app.appDirectoriesOverride`를
`./app-data`로 지정해 빌드합니다. 실행 중에는 앱이 실행 파일 위치를 기준으로
포터블 폴더(`CommHub.exe` 옆 또는 macOS의 `CommHub.app` 옆)의 `app-data/`를
찾아 사용하고, 없으면 생성합니다. `.commhub-portable` 또는 `README.txt`의
`CommHub Portable` 문구로 포터블 실행을 판별하므로 이 파일들을 삭제하지 마세요.
이 설정은 기존 `src-tauri/tauri.conf.json`에는 적용하지 않습니다.
단, X(트위터) 로그인 쿠키(`auth_token`, `ct0`)는 예외적으로 OS 키체인에만 저장됩니다.
실행 위치가 읽기 전용이면 앱은 자동으로 쓰기 가능한 사용자 데이터 폴더로 전환합니다.

## macOS 서명

Apple Developer ID가 없는 상태에서는 빌드 스크립트가 `.app` 번들을 ad-hoc 서명
(`codesign --force --deep --sign -`)합니다. ad-hoc 서명은 공증(notarization)이 아니므로
다운로드한 앱을 처음 실행할 때 Gatekeeper가 한 번 차단하며, 사용자는
`시스템 설정 > 개인정보 보호 및 보안 > 보안 > 확인 없이 열기`로 허용해야 합니다.
Apple Developer ID 인증서가 있으면 `bundle.macOS.signingIdentity` 설정과
`xcrun notarytool`로 서명·공증·staple하도록 확장할 수 있습니다.

## 요구 사항

- Node.js, Rust, Tauri CLI(프로젝트 devDependencies)
- macOS 빌드: `rustup target add aarch64-apple-darwin x86_64-apple-darwin`
- Windows 크로스 빌드 (macOS/Linux에서):
  - `rustup target add x86_64-pc-windows-msvc`
  - `cargo-xwin` (`cargo install cargo-xwin` 또는 릴리스 바이너리)
  - LLVM (`brew install llvm`)

## 실행

```bash
# macOS universal .app 패키지
node portable/build-portable.mjs mac

# Windows x64 크로스 빌드 패키지 (macOS/Linux)
node portable/build-portable.mjs win

# 둘 다
node portable/build-portable.mjs all
```

Windows에서 네이티브로 빌드할 때는 `win` 명령 대신 일반 `npx tauri build --no-bundle --config
portable/tauri.portable.conf.json`으로 만든 exe를 사용하거나, `cargo-xwin` 대신 기본 cargo를
쓰도록 스크립트를 조정하면 됩니다.
