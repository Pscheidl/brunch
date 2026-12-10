// Verify the admin editor using real static assets and an in-memory API.
const assert = require('node:assert/strict')
const path = require('node:path')
const { chromium } = require('playwright')

async function main() {
  const browser = await chromium.launch({ headless: true, args: ['--no-sandbox'] })
  try {
    const page = await browser.newPage({ locale: 'cs-CZ' })
    page.setDefaultTimeout(5000)
    const base = 'http://brunch.test'
    const root = path.resolve(__dirname, '../public')
    const endpoint = '/api/admin/teya-settings'
    const webhook = 'https://shop.example.test/api/payments/teya/webhook'
    const secret = 'browser-test-client-secret'
    const publicKey = '-----BEGIN PUBLIC KEY-----\nTEST-ONLY-KEY\n-----END PUBLIC KEY-----'
    const saves = []
    const errors = []
    let settings = { managed: true, environment: 'production', configured: false, enabled: false, store_locked: false, store_id: '', client_id: '', webhook_url: webhook, version: 'v0' }

    page.on('pageerror', error => errors.push(error.message))
    await page.route('**/*', async route => {
      const request = route.request()
      const { origin, pathname } = new URL(request.url())
      if (origin === base) {
        if (pathname === '/api/auth/me') {
          return route.fulfill({ json: { user: { id: 'admin', email: 'admin@example.test', is_admin: true } } })
        }
        if (pathname === endpoint) {
          if (request.method() === 'GET') return route.fulfill({ json: settings })
          if (request.method() === 'PUT') {
            const body = request.postDataJSON()
            if (body.version !== settings.version) {
              return route.fulfill({ status: 409, json: { error: 'Nastavení se mezitím změnilo.' } })
            }
            saves.push(body)
            settings = { ...settings, store_id: body.store_id, client_id: body.client_id, configured: true, enabled: body.enabled, store_locked: body.enabled, version: `v${saves.length}` }
            return route.fulfill({ json: settings })
          }
        }
        if (!pathname.startsWith('/api/')) {
          const asset = pathname.endsWith('/') ? `${pathname}index.html` : pathname
          const filename = path.resolve(root, `.${asset}`)
          if (filename.startsWith(`${root}${path.sep}`)) return route.fulfill({ path: filename })
        }
      }
      errors.push(`Unexpected request ${request.method()} ${request.url()}`)
      return route.abort()
    })

    const field = name => page.locator(`#content [name="${name}"]`)
    const saveButton = page.getByRole('button', { name: 'Uložit nastavení', exact: true })
    async function save(expectedStatus = 200) {
      const response = page.waitForResponse(item => item.url() === `${base}${endpoint}` && item.request().method() === 'PUT')
      await saveButton.click()
      assert.equal((await response).status(), expectedStatus)
    }

    await page.goto(`${base}/admin/#teya-settings`)
    await page.getByRole('heading', { name: 'Platby Teya', exact: true }).waitFor()
    assert.equal(await page.getByRole('link', { name: 'Platby Teya', exact: true }).getAttribute('href'), '#teya-settings')
    assert.equal(await field('enabled').isChecked(), false)
    assert.equal(await field('webhook_url').inputValue(), webhook)
    assert.equal(await field('webhook_url').evaluate(node => node.readOnly), true)
    assert.equal(await field('client_secret').getAttribute('type'), 'password')
    await field('store_id').fill('store-1')
    await field('client_id').fill('client-1')
    assert.equal(await field('client_secret').evaluate(node => node.validity.valueMissing), true)
    assert.equal(await field('webhook_public_key').evaluate(node => node.validity.valueMissing), true)
    await field('client_secret').fill(secret)
    await field('webhook_public_key').fill(publicKey)
    await save()
    assert.deepEqual(saves[0], { version: 'v0', enabled: false, store_id: 'store-1', client_id: 'client-1', client_secret: secret, webhook_public_key: publicKey })
    await page.waitForFunction(() => ['client_secret', 'webhook_public_key'].every(name => document.querySelector(`[name="${name}"]`)?.value === ''))
    assert.equal(await field('enabled').isChecked(), false)

    await page.reload()
    assert.equal(await field('store_id').inputValue(), 'store-1')
    assert.equal(await field('client_id').inputValue(), 'client-1')
    assert.equal(await field('client_secret').inputValue(), '')
    assert.equal(await field('webhook_public_key').inputValue(), '')
    await field('client_id').fill('client-2')
    assert.equal(await field('client_secret').evaluate(node => node.validity.valueMissing), true)
    await field('client_id').fill('client-1')
    await field('enabled').check()
    await save()
    assert.deepEqual(saves[1], { version: 'v1', enabled: true, store_id: 'store-1', client_id: 'client-1', client_secret: '', webhook_public_key: '' })
    await page.reload()
    assert.equal(await field('enabled').isChecked(), true)
    assert.equal(await field('store_id').evaluate(node => node.readOnly), true)
    await field('enabled').uncheck()
    await save()
    assert.deepEqual(saves[2], { ...saves[1], version: 'v2', enabled: false })
    await page.reload()
    assert.equal(await field('store_id').evaluate(node => node.readOnly), false, 'A disabled store with no attempts can be edited')
    await field('store_id').fill('store-2')
    assert.equal(await field('client_secret').evaluate(node => node.validity.valueMissing), true)
    assert.equal(await field('webhook_public_key').evaluate(node => node.validity.valueMissing), true)
    assert.equal(await field('enabled').isDisabled(), true)
    await field('store_id').fill('store-1')
    await field('client_id').fill('client-2')
    await field('client_secret').fill('new-browser-test-secret')
    await field('enabled').check()
    settings = { ...settings, version: 'v4' }
    await save(409)
    await page.getByRole('alert').filter({ hasText: 'Nastavení se mezitím změnilo.' }).waitFor()
    assert.equal(await field('client_id').inputValue(), 'client-2')
    assert.equal(await field('client_secret').inputValue(), 'new-browser-test-secret')
    assert.match(await page.getByRole('status').innerText(), /Online platba je pro nové objednávky vypnutá/)
    await page.getByRole('button', { name: 'Obnovit', exact: true }).click()
    await page.waitForFunction(() => document.querySelector('[name="client_id"]')?.value === 'client-1')
    assert.equal(await field('enabled').isChecked(), false)
    assert.equal(await field('client_secret').inputValue(), '')
    settings = { ...settings, store_locked: true }
    await page.reload()
    assert.equal(await field('enabled').isChecked(), false)
    assert.equal(await field('store_id').evaluate(node => node.readOnly), true, 'A store with a payment attempt stays locked after deactivation')
    settings = { ...settings, managed: false }
    await page.reload()
    await page.getByText('Úpravy prostřednictvím administrace nejsou na tomto serveru povolené.', { exact: false }).waitFor()
    assert.equal(await saveButton.count(), 0)
    assert.deepEqual(errors, [])
    console.log('Passed: initial credentials, redacted reload, activation and deactivation, stale edits, and read-only server-managed settings.')
  } finally {
    await browser.close()
  }
}

main().catch(error => { console.error(error); process.exitCode = 1 })
