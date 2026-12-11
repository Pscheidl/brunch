export const consentKey = 'brunch-analytics-consent'
export const expiryKey = 'brunch-analytics-consent-until'
export const lifetime = 365 * 86400

export function validId(value) {
  return typeof value === 'string' && /^G-[A-Z0-9]{1,62}$/.test(value)
}

export function consent() {
  try {
    const until = Number(localStorage.getItem(expiryKey))
    if (!Number.isFinite(until) || until <= Date.now()) return null
    const choice = localStorage.getItem(consentKey)
    return ['granted', 'denied'].includes(choice) ? choice : null
  } catch { return null }
}

export function publicPage(href) {
  const url = new URL(href)
  if (url.origin !== location.origin || url.username || url.password) return null
  const shop = url.pathname === '/'
  if (!shop && url.pathname !== '/obchodni-podminky/' && url.pathname !== '/obchodni-podminky/index.html') return null
  if (url.hash && !['#nabidka', '#jak-to-funguje'].includes(url.hash)) return null
  if (['login_token', 'signin', 'payment_return', 'checkout', 'invite', 'token', 'invoice'].some(key => url.searchParams.has(key))) return null
  const product = shop && url.searchParams.get('product')
  if (product && /^[1-9]\d{0,18}$/.test(product)) return url.origin + '/?product=' + product
  return url.origin + (shop ? '/' : '/obchodni-podminky/')
}

export function safeReferrer(value) {
  if (!value) return ''
  try {
    const url = new URL(value)
    if (!['http:', 'https:'].includes(url.protocol) || url.username || url.password) return ''
    return url.origin === location.origin ? publicPage(url.href) || '' : url.origin
  } catch { return '' }
}

export function safeCampaign(value) {
  return typeof value === 'string' && /^[\p{L}\d][\p{L}\d _-]{0,39}$/u.test(value)
    && !/\d{7}|[a-f\d]{20}|^[a-f\d]{8}-[a-f\d]{4}-/i.test(value)
}

export function clearAnalyticsCookies() {
  try {
    for (const cookie of document.cookie.split(';')) {
      const name = cookie.trim().split('=')[0]
      if (/^(?:brunch_ga|_ga)(?:_[A-Z0-9_-]+)?$/i.test(name)) {
        const expire = name + '=; Path=/; Max-Age=0; SameSite=Lax'
        document.cookie = expire
        // Early versions of the Google loader also wrote domain-scoped GA cookies.
        document.cookie = expire + '; Domain=' + location.hostname
      }
    }
  } catch { /* Cookie access may be disabled in the browser. */ }
}
