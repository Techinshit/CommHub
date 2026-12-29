#!/usr/bin/env node
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const portableDir = path.join(root, 'portable');
const distDir = path.join(portableDir, 'dist');
const configPath = path.join(portableDir, 'tauri.portable.conf.json');
const version = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8')).version;

function run(command, args, options = {}) {
  const result = spawnSync(command, args, {
    cwd: root,
    stdio: 'inherit',
    ...options,
  });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

function copyCommonFiles(stageDir) {
  copyFileSync(path.join(root, 'LICENSE'), path.join(stageDir, 'LICENSE'));
  copyFileSync(path.join(portableDir, 'README-portable.txt'), path.join(stageDir, 'README.txt'));
  writeFileSync(path.join(stageDir, '.commhub-portable'), 'portable\n');
}

function buildMac() {
  if (process.platform !== 'darwin') {
    throw new Error('macOS package can only be built on macOS.');
  }

  const target = 'universal-apple-darwin';
  console.log(`[portable] building macOS ${target}...`);
  run('npx', [
    'tauri',
    'build',
    '--target',
    target,
    '--bundles',
    'app',
    '--config',
    configPath,
  ]);

  const appPath = path.join(
    root,
    'src-tauri',
    'target',
    target,
    'release',
    'bundle',
    'macos',
    'CommHub.app',
  );
  if (!existsSync(appPath)) {
    throw new Error(`macOS app bundle not found: ${appPath}`);
  }

  const stageRoot = path.join(distDir, 'macos');
  const stageDir = path.join(stageRoot, 'CommHub-Portable');
  rmSync(stageDir, { recursive: true, force: true });
  mkdirSync(stageDir, { recursive: true });

  const stagedApp = path.join(stageDir, 'CommHub.app');
  run('ditto', [appPath, stagedApp]);
  // Tauri does not sign the .app bundle when no signing identity is configured.
  // Ad-hoc sign the bundle so Gatekeeper can present the standard Open Anyway flow.
  run('codesign', ['--force', '--deep', '--sign', '-', stagedApp]);
  run('codesign', ['--verify', '--deep', '--strict', '--verbose=2', stagedApp]);
  copyCommonFiles(stageDir);

  const zipPath = path.join(distDir, `CommHub-Portable-${version}-macos-universal.zip`);
  rmSync(zipPath, { force: true });
  run('ditto', [
    '-c',
    '-k',
    '--norsrc',
    '--noextattr',
    '--keepParent',
    stageDir,
    zipPath,
  ]);
  console.log(`[portable] created ${path.relative(root, zipPath)}`);
}

function findWindowsExe(releaseDir) {
  const candidates = ['comm-hub-tauri.exe', 'CommHub.exe'];
  for (const name of candidates) {
    const candidate = path.join(releaseDir, name);
    if (existsSync(candidate)) return candidate;
  }
  const exeFiles = existsSync(releaseDir)
    ? readdirSync(releaseDir).filter((name) => name.toLowerCase().endsWith('.exe'))
    : [];
  if (exeFiles.length === 1) return path.join(releaseDir, exeFiles[0]);
  throw new Error(`Windows executable not found in ${releaseDir}`);
}

function buildWindows() {
  const target = 'x86_64-pc-windows-msvc';
  console.log(`[portable] building Windows ${target}...`);

  const args = [
    'tauri',
    'build',
    '--no-bundle',
    '--target',
    target,
    '--config',
    configPath,
  ];
  if (process.platform !== 'win32') {
    args.push('--runner', path.join(portableDir, 'cargo-xwin-runner.sh'));
  }
  run('npx', args);

  const releaseDir = path.join(root, 'src-tauri', 'target', target, 'release');
  const exePath = findWindowsExe(releaseDir);

  const stageRoot = path.join(distDir, 'windows');
  const stageDir = path.join(stageRoot, 'CommHub-Portable');
  rmSync(stageDir, { recursive: true, force: true });
  mkdirSync(stageDir, { recursive: true });
  copyFileSync(exePath, path.join(stageDir, 'CommHub.exe'));
  copyCommonFiles(stageDir);

  const zipPath = path.join(distDir, `CommHub-Portable-${version}-windows-x64.zip`);
  rmSync(zipPath, { force: true });
  if (process.platform === 'win32') {
    run('powershell', [
      '-NoProfile',
      '-Command',
      `Compress-Archive -Force -Path '${stageDir}' -DestinationPath '${zipPath}'`,
    ]);
  } else {
    run('zip', ['-r', '-q', zipPath, 'CommHub-Portable'], { cwd: stageRoot });
  }
  console.log(`[portable] created ${path.relative(root, zipPath)}`);
}

const command = process.argv[2] ?? (process.platform === 'darwin' ? 'mac' : 'all');
try {
  if (command === 'mac') {
    buildMac();
  } else if (command === 'win') {
    buildWindows();
  } else if (command === 'all') {
    buildMac();
    buildWindows();
  } else {
    console.error('Usage: node portable/build-portable.mjs [mac|win|all]');
    process.exit(1);
  }
} catch (error) {
  console.error(`[portable] ${error instanceof Error ? error.message : String(error)}`);
  process.exit(1);
}
