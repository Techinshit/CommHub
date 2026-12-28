import React, { useEffect, useMemo, useRef } from 'react';
import DOMPurify from 'dompurify';
import { commHubApi } from '../api/commHub';
import { PURIFY_CONFIG } from '../lib/sanitize';
import { isSnsSource } from '../lib/sources';
import type { SourceSite } from '../types';

interface ProxiedHtmlProps {
  html: string;
  source: SourceSite;
  className?: string;
}

function normalizeUrl(raw: string, source: SourceSite): string {
  const value = raw.trim();
  if (!value) return '';
  if (value.startsWith('//')) return `https:${value}`;
  if (value.startsWith('/')) {
    if (source === 'dcinside') return `https://m.dcinside.com${value}`;
    if (source === 'arcalive') return `https://arca.live${value}`;
  }
  return value;
}

/**
 * 본문/댓글 HTML을 살균한 뒤 이미지·영상·포스터를 로컬 프록시를 통해 불러온다.
 * 원본 사이트는 Referer/쿠키 없이 미디어 요청을 403으로 막기 때문이다.
 */
export const ProxiedHtml: React.FC<ProxiedHtmlProps> = ({
  html,
  source,
  className,
}) => {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const sanitizedHtml = useMemo(() => {
    const template = document.createElement('template');
    template.innerHTML = html;

    // 디시인사이드의 움직이는 콘(움짤콘)은 서버 HTML에서 <img data-mp4=... data-gif=...>로 내려온다.
    // 모바일 페이지 JS도 이 이미지를 <video autoplay loop muted>로 바꿔 재생하므로 동일하게 변환한다.
    template.content.querySelectorAll('img[data-mp4]').forEach((node) => {
      const img = node as HTMLImageElement;
      const mp4 = normalizeUrl(img.getAttribute('data-mp4') || '', source);
      if (!/^https?:\/\//i.test(mp4)) {
        img.removeAttribute('data-mp4');
        return;
      }

      const video = document.createElement('video');
      video.setAttribute('autoplay', '');
      video.setAttribute('loop', '');
      video.setAttribute('muted', '');
      video.setAttribute('playsinline', '');
      video.setAttribute('preload', 'auto');
      const cls = img.getAttribute('class');
      if (cls) video.setAttribute('class', cls);
      const label = img.getAttribute('title') || img.getAttribute('alt');
      if (label) {
        video.setAttribute('title', label);
        video.setAttribute('aria-label', label);
      }
      const gif = normalizeUrl(img.getAttribute('data-gif') || '', source);
      if (/^https?:\/\//i.test(gif)) {
        video.setAttribute('data-gif', gif);
      }

      const sourceEl = document.createElement('source');
      sourceEl.setAttribute('src', mp4);
      sourceEl.setAttribute('type', 'video/mp4');
      video.appendChild(sourceEl);
      img.replaceWith(video);
    });

    // data-mp4가 없고 data-gif만 있는 이미지는 정적 썸네일(data-original) 대신 움직이는 GIF를 사용한다.
    template.content.querySelectorAll('img[data-gif]').forEach((node) => {
      const img = node as HTMLImageElement;
      const gif = normalizeUrl(img.getAttribute('data-gif') || '', source);
      if (!/^https?:\/\//i.test(gif)) return;
      img.setAttribute('src', gif);
      img.removeAttribute('data-original');
    });

    const clean = DOMPurify.sanitize(template.innerHTML, PURIFY_CONFIG);
    if (!clean.toLowerCase().includes('<iframe')) return clean;

    // 외부 iframe은 영상 임베드(YouTube/Vimeo)만 허용하고 나머지는 제거한다.
    const iframeTemplate = document.createElement('template');
    iframeTemplate.innerHTML = clean;
    const allowedHosts = new Set([
      'www.youtube.com',
      'youtube.com',
      'www.youtube-nocookie.com',
      'player.vimeo.com',
    ]);
    iframeTemplate.content.querySelectorAll('iframe').forEach((frame) => {
      const raw = frame.getAttribute('src') || '';
      const url = normalizeUrl(raw, source);
      try {
        const parsed = new URL(url);
        if (parsed.protocol !== 'https:' || !allowedHosts.has(parsed.hostname)) {
          frame.remove();
          return;
        }
        frame.setAttribute('src', parsed.toString());
        frame.setAttribute('loading', 'lazy');
        frame.setAttribute('referrerpolicy', 'strict-origin-when-cross-origin');
      } catch {
        frame.remove();
      }
    });
    return iframeTemplate.innerHTML;
  }, [html, source]);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    // SNS 본문은 https 미디어만 직접 렌더링하고 로컬 미디어 프록시를 사용하지 않는다.
    if (isSnsSource(source)) {
      container.querySelectorAll('img').forEach((node) => {
        const img = node as HTMLImageElement;
        const raw = img.getAttribute('src') || '';
        let safe = false;
        try {
          safe = new URL(raw).protocol === 'https:';
        } catch {
          safe = false;
        }
        if (!safe) {
          img.remove();
          return;
        }
        img.setAttribute('referrerpolicy', 'no-referrer');
        img.removeAttribute('srcset');
      });
      container.querySelectorAll('video').forEach((node) => {
        const video = node as HTMLVideoElement;
        const poster = video.getAttribute('poster');
        if (poster && !/^https:\/\//i.test(poster)) {
          video.removeAttribute('poster');
        }
        const direct = video.getAttribute('src');
        if (direct && !/^https:\/\//i.test(direct)) {
          video.removeAttribute('src');
        }
        video.querySelectorAll('source').forEach((sourceEl) => {
          const src = sourceEl.getAttribute('src') || '';
          if (!/^https:\/\//i.test(src)) sourceEl.remove();
        });
        if (!video.getAttribute('src') && video.querySelectorAll('source').length === 0) {
          video.remove();
        }
      });
      return;
    }

    const proxySource: 'dcinside' | 'arcalive' = source;
    let cancelled = false;

    const proxyImage = async (img: HTMLImageElement) => {
      const raw =
        img.getAttribute('data-gif') ||
        img.getAttribute('data-original') ||
        img.getAttribute('data-orig') ||
        img.getAttribute('data-src') ||
        img.getAttribute('src') ||
        '';
      if (!raw || raw.startsWith('data:')) return;

      const normalized = normalizeUrl(raw, source);
      if (!normalized || normalized.startsWith('data:')) return;
      if (normalized !== raw) img.setAttribute('src', normalized);

      try {
        const dataUrl = await commHubApi.proxyImageDataUrl(proxySource, normalized);
        if (!cancelled && dataUrl) {
          img.setAttribute('src', dataUrl);
          img.removeAttribute('srcset');
        }
      } catch {
        // 프록시 실패 시 원본 URL 유지
      }
    };

    const proxyVideo = async (video: HTMLVideoElement) => {
      const tasks: Promise<void>[] = [];
      const fallbackGif = video.getAttribute('data-gif');
      let fellBack = false;

      // mp4 재생에 실패하면 디시 모바일 페이지처럼 GIF로 대체한다.
      const fallbackToGif = () => {
        if (cancelled || fellBack || !fallbackGif) return;
        fellBack = true;
        const img = document.createElement('img');
        const cls = video.getAttribute('class');
        if (cls) img.setAttribute('class', cls);
        const label = video.getAttribute('title');
        if (label) img.setAttribute('alt', label);
        img.setAttribute('src', normalizeUrl(fallbackGif, source));
        video.replaceWith(img);
        void proxyImage(img);
      };
      if (fallbackGif) {
        video.addEventListener('error', fallbackToGif);
        video.querySelectorAll('source').forEach((sourceEl) => {
          sourceEl.addEventListener('error', fallbackToGif);
        });
      }

      const proxyMediaAttr = async (element: Element, attr: string) => {
        const raw = element.getAttribute(attr);
        if (!raw || raw.startsWith('data:') || raw.startsWith('blob:')) return;
        const normalized = normalizeUrl(raw, source);
        if (!/^https?:\/\//i.test(normalized)) return;
        try {
          const proxied = await commHubApi.mediaProxyUrl(proxySource, normalized);
          if (cancelled || !proxied) return;
          element.setAttribute(attr, proxied);
        } catch {
          // 실패 시 원본 유지
        }
      };

      if (video.getAttribute('src')) {
        tasks.push(proxyMediaAttr(video, 'src'));
      }
      video.querySelectorAll('source').forEach((sourceEl) => {
        if (sourceEl.getAttribute('src')) {
          tasks.push(proxyMediaAttr(sourceEl, 'src'));
        }
      });
      if (video.getAttribute('poster')) {
        tasks.push(proxyMediaAttr(video, 'poster'));
      }

      await Promise.all(tasks);
      if (!cancelled && !fellBack) {
        video.muted = true;
        try {
          video.load();
        } catch {
          // ignore
        }
        void video.play().catch(() => {});
      }
    };

    container.querySelectorAll('img').forEach((img) => {
      void proxyImage(img as HTMLImageElement);
    });
    container.querySelectorAll('video').forEach((video) => {
      void proxyVideo(video as HTMLVideoElement);
    });

    return () => {
      cancelled = true;
    };
  }, [sanitizedHtml, source]);

  const handleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const anchor = (e.target as HTMLElement).closest('a');
    const href = anchor?.getAttribute('href');
    if (!anchor || !href) return;

    const url = normalizeUrl(href, source);
    if (!/^https?:\/\//i.test(url)) return;

    // 앱 웹뷰가 원문 사이트로 이동하지 않도록 외부 브라우저로 넘긴다.
    e.preventDefault();
    void commHubApi.openExternalUrl(url).catch(() => {});
  };

  return (
    <div
      ref={containerRef}
      className={className}
      onClick={handleClick}
      dangerouslySetInnerHTML={{ __html: sanitizedHtml }}
    />
  );
};
