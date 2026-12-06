// Local, mocked browser checks for contact settings and removal of intro-image controls.
const { chromium } = require('playwright')
const assert = require('node:assert/strict')
const fs = require('node:fs/promises')
const path = require('node:path')
const http = require('node:http')

async function main() {
  const root = path.resolve('public')
  const output = path.resolve('output/site-settings-admin-browser')
  await fs.mkdir(output, { recursive: true })
  const server = http.createServer(async (request, response) => {
    try {
      const pathname = decodeURIComponent(new URL(request.url, 'http://localhost').pathname)
      const filename = path.resolve(root, `.${pathname.endsWith('/') ? `${pathname}index.html` : pathname}`)
      if (!filename.startsWith(`${root}${path.sep}`)) throw new Error('Invalid path')
      const body = await fs.readFile(filename)
      const contentType = { '.html': 'text/html', '.js': 'application/javascript', '.css': 'text/css', '.svg': 'image/svg+xml', '.webp': 'image/webp' }[path.extname(filename)] || 'application/octet-stream'
      response.writeHead(200, { 'Content-Type': contentType })
      response.end(body)
    } catch { response.writeHead(404); response.end('Not found') }
  })
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve))
  const base = `http://127.0.0.1:${server.address().port}`
  const browser = await chromium.launch({ headless: true, args: ['--no-sandbox'] })
  const page = await browser.newPage({ viewport: { width: 1440, height: 1100 }, locale: 'cs-CZ' })
  const errors = []
  const saves = []
  const contacts = { public_contact_email: '', public_contact_phone: '', seller_name: '', seller_address: '', seller_ico: '', delivery_area_label: '' }
  let settings = { ...contacts, version: 1 }
  page.on('pageerror', error => errors.push(error.message))
  await page.route('**/api/**', async route => {
    const request = route.request()
    const url = new URL(request.url())
    const reply = (json, status = 200) => route.fulfill({ status, json })
    if (url.pathname === '/api/auth/me') return reply({ user: { id: 'admin', email: 'admin@example.test', is_admin: true } })
    if (url.pathname === '/api/admin/settings') return reply({ delivery_fee_cents: 4900, free_delivery_from_cents: 35000, order_email: 'orders@example.test', additional_order_emails: [], delivery_slots: ['07:00–09:00'], banquet_minimum_quantity: 30, version: 1 })
    if (url.pathname === '/api/admin/site-settings') {
      if (request.method() === 'GET') return reply(settings)
      const payload = request.postDataJSON()
      saves.push(payload)
      if (payload.version !== settings.version) return reply({ error: 'Nastavení mezitím změnil jiný správce.' }, 409)
      settings = { ...payload, version: settings.version + 1 }
      return reply(settings)
    }
    errors.push(`Unexpected API request ${request.method()} ${url.pathname}`)
    return route.abort()
  })
  const save = async () => {
    const response = page.waitForResponse(item => item.url().endsWith('/api/admin/site-settings') && item.request().method() === 'PUT')
    await page.getByRole('button', { name: 'Uložit a zveřejnit', exact: true }).click()
    return response
  }
  try {
    await page.goto(`${base}/admin/#site-settings`)
    await page.getByRole('heading', { name: 'Obecné nastavení webu', exact: true }).waitFor()
    assert.equal(await page.locator('input[type="file"], [name="hero_image_alt"], .hero-settings-preview').count(), 0, 'Intro image controls have been removed')
    assert.equal(await page.getByRole('button', { name: 'Použít výchozí fotografii', exact: true }).count(), 0)
    await page.getByLabel('Název provozovatele', { exact: true }).fill('  Testovací pekárna  ')
    await page.getByLabel('Veřejný kontaktní e-mail', { exact: true }).fill('info@example.test')
    await page.getByLabel('Oblast rozvozu pro zákazníky', { exact: true }).fill('Praha 1 až 5')
    assert.equal((await save()).status(), 200)
    await page.getByText('Nastavení webu bylo zveřejněno.', { exact: true }).waitFor()
    assert.deepEqual(saves[0], { ...contacts, seller_name: 'Testovací pekárna', public_contact_email: 'info@example.test', delivery_area_label: 'Praha 1 až 5', version: 1 })
    await page.getByLabel('Název provozovatele', { exact: true }).fill('Rozepsaná změna')
    settings = { ...settings, version: 3 }
    assert.equal((await save()).status(), 409)
    await page.locator('[data-form-error]').getByText('Nastavení mezitím změnil jiný správce.', { exact: false }).waitFor()
    assert.equal(await page.getByLabel('Název provozovatele', { exact: true }).inputValue(), 'Rozepsaná změna', 'Conflict preserves the contact draft')
    assert.equal(await page.locator('#notice').isHidden(), true)
    assert.equal(settings.seller_name, 'Testovací pekárna')
    assert.equal(saves[1].version, 2)
    await page.getByRole('button', { name: 'Obnovit', exact: true }).click()
    await page.getByRole('heading', { name: 'Veřejné kontakty a provozovatel', exact: true }).waitFor()
    assert.equal(await page.getByLabel('Název provozovatele', { exact: true }).inputValue(), 'Testovací pekárna')
    await page.getByLabel('Název provozovatele', { exact: true }).fill('Po obnovení')
    assert.equal((await save()).status(), 200)
    assert.equal(saves[2].version, 3)
    for (const width of [1440, 390, 320]) {
      await page.setViewportSize({ width, height: 844 })
      assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), `Editor fits ${width}px`)
      await page.screenshot({ path: path.join(output, `editor-${width}.png`), fullPage: true })
    }
    assert.deepEqual(errors, [], 'Contact editing makes no image-upload requests')
    console.log(JSON.stringify({ result: 'passed', checks: ['intro photo controls removed', 'public contacts save without photo fields', 'version conflict preserves draft', 'refresh restores current contacts', 'desktop and mobile layouts', 'no browser errors or image-upload requests'], screenshots: output }, null, 2))
  } finally {
    await browser.close()
    await new Promise(resolve => server.close(resolve))
  }
}
main().catch(error => { console.error(error); process.exitCode = 1 })
