// Verify the admin SMTP form against isolated API fixtures.
const assert = require('node:assert/strict')
const { randomUUID } = require('node:crypto')
const path = require('node:path')
const { chromium } = require('playwright')

async function main() {
  const browser = await chromium.launch({ headless: true })
  const page = await browser.newPage({ locale: 'cs-CZ', viewport: { width: 360, height: 800 } })
  const origin = 'https://brunch.example.test'
  const endpoint = '/api/admin/mail/smtp'
  let settings = { host: 'initial.example.test', port: 587, username: 'admin@example.test', has_password: true, can_reuse_password: true, version: '0', editable: true }
  const requests = []
  const errors = []
  const secret = randomUUID()
  let rejectLoad = true
  let finishProbe
  let denyAccess = false
  page.on('pageerror', error => errors.push(error.message))
  await page.route('**/*', async route => {
    const request = route.request()
    const url = new URL(request.url())
    const reply = (json, status = 200) => route.fulfill({ json, status })
    if (url.origin === origin) {
      if (!url.pathname.startsWith('/api/')) return route.fulfill({ path: path.join('public', url.pathname === '/admin/' ? '/admin/index.html' : url.pathname) })
      if (url.pathname === '/api/auth/me') return reply({ user: { is_admin: !denyAccess, email: 'admin@example.test' } })
      if (url.pathname === '/api/admin/mail/history') return reply({ messages: [], page: 1, total: 0, page_size: 25 })
      if (url.pathname === '/api/admin/mail/broadcast') return reply({ recipient_count: 0 })
      if (url.pathname === endpoint && request.method() === 'GET') {
        if (rejectLoad) { rejectLoad = false; return reply({ error: 'Dočasná chyba načtení.' }, 503) }
        return reply(settings)
      }
      if (url.pathname === endpoint || url.pathname === endpoint + '/test') {
        const data = request.postDataJSON()
        requests.push({ data, method: request.method(), pathname: url.pathname })
        if (denyAccess) return reply({ error: 'Oprávnění vypršelo.' }, 403)
        if (data.version !== settings.version) return reply({ error: 'Nastavení změnil jiný správce.' }, 409)
        if (data.password === 'bad-test-value') return reply({ error: 'Přihlášení k serveru se nezdařilo.' }, 400)
        if (request.method() === 'POST') {
          await new Promise(resolve => { finishProbe = resolve })
          return reply({ ok: true })
        }
        settings = { ...settings, host: data.host, port: data.port, username: data.username, version: randomUUID() }
        return reply(settings)
      }
    }
    errors.push(`Unexpected request ${request.method()} ${url.pathname}`)
    return route.abort()
  })
  const open = page.getByRole('button', { name: 'Nastavení SMTP', exact: true })
  const dialog = page.getByRole('dialog')
  const test = dialog.getByRole('button', { name: 'Ověřit připojení' })
  const save = dialog.getByRole('button', { name: 'Ověřit a uložit' })
  const host = dialog.getByLabel('SMTP server', { exact: true })
  const port = dialog.getByLabel('Port a zabezpečení')
  const username = dialog.getByLabel('Uživatelské jméno')
  const password = dialog.getByLabel('Heslo ke schránce')
  const verified = dialog.getByText('Připojení i přihlášení k SMTP serveru proběhly úspěšně.')
  async function checkConnection() {
    const pending = page.waitForRequest(request => request.url() === origin + endpoint + '/test')
    await test.click()
    await pending
    assert(await save.isDisabled())
    assert(await host.isDisabled())
    finishProbe()
    await verified.waitFor()
  }
  try {
    await page.goto(origin + '/admin/#mail')
    await open.click()
    await dialog.getByText('Dočasná chyba načtení.').waitFor()
    await dialog.getByRole('button', { name: 'Zkusit znovu' }).click()
    assert.equal(await host.inputValue(), settings.host)
    assert.equal(await password.inputValue(), '')
    assert(!(await password.evaluate(input => input.required)))
    await checkConnection()
    const first = requests.at(-1)
    assert.equal(first.method, 'POST')
    assert.equal(first.pathname, endpoint + '/test')
    assert.deepEqual(first.data, { host: settings.host, port: 587, username: settings.username, version: '0' })
    await port.selectOption('465')
    assert(await password.evaluate(input => input.required))
    assert(!(await verified.isVisible()))
    await port.selectOption('587')
    await username.fill('obchod@example.test')
    assert(await password.evaluate(input => input.required))
    await username.fill(settings.username)
    assert(!(await password.evaluate(input => input.required)))
    await host.fill('smtp.example.test')
    await test.click()
    assert.equal(requests.length, 1)
    await password.fill('bad-test-value')
    await save.click()
    await dialog.getByRole('alert').filter({ hasText: 'Přihlášení k serveru se nezdařilo.' }).waitFor()
    assert.equal(settings.host, 'initial.example.test')
    await password.fill(secret)
    await checkConnection()
    assert.equal(settings.host, 'initial.example.test')
    const stored = await page.evaluate(() => JSON.stringify([localStorage, sessionStorage]))
    assert(!stored.includes(secret))
    await save.click()
    await page.getByText('Nastavení SMTP bylo ověřeno a uloženo.').waitFor()
    assert.equal(requests.at(-1).method, 'PUT')
    assert.equal(requests.at(-1).data.password, secret)
    await open.click()
    assert.equal(await password.inputValue(), '')
    assert.equal(await host.inputValue(), 'smtp.example.test')
    assert(!(await password.evaluate(input => input.required)))
    assert(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth + 1))
    settings.version = randomUUID()
    await save.click()
    await dialog.getByText(/Zavřete okno a otevřete znovu Nastavení SMTP/).waitFor()
    await dialog.getByRole('button', { name: 'Zrušit' }).click()
    settings.editable = false
    await open.click()
    await dialog.getByText(/Úpravy SMTP jsou na tomto serveru vypnuté/).waitFor()
    assert.equal(await password.count(), 0)
    await dialog.getByRole('button', { name: 'Zavřít okno' }).click()
    settings.editable = true
    settings.can_reuse_password = false
    await open.click()
    assert(await password.evaluate(input => input.required))
    await password.fill(secret)
    denyAccess = true
    await save.click()
    await page.getByRole('heading', { name: 'Přístup do administrace' }).waitFor()
    await page.waitForFunction(() => document.querySelector('#editor input[type=password]').value === '')
    assert.deepEqual(errors, [])
    console.log('Passed SMTP admin form: test and save, credentials, concurrency, errors, permissions and mobile layout.')
  } finally { await browser.close() }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
