export const PURIFY_CONFIG = {
  ALLOWED_TAGS: [
    'p', 'br', 'div', 'span', 'b', 'strong', 'i', 'em', 'u', 's', 'strike',
    'blockquote', 'pre', 'code', 'ul', 'ol', 'li', 'h1', 'h2', 'h3', 'h4',
    'img', 'video', 'source', 'iframe', 'a', 'table', 'thead', 'tbody', 'tr', 'th', 'td',
    'figure', 'figcaption',
  ],
  ALLOWED_ATTR: [
    'href', 'src', 'data-src', 'data-orig', 'data-original', 'data-gif', 'data-mp4', 'alt', 'title', 'width', 'height',
    'controls', 'autoplay', 'loop', 'muted', 'playsinline', 'preload', 'poster',
    'type', 'class', 'data-originalurl', 'allowfullscreen', 'frameborder',
    'loading', 'referrerpolicy', 'allow',
  ],
  ALLOW_DATA_ATTR: false,
};
