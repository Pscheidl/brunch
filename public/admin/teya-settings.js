'use strict'

async function teyaSettingsPage() {
  const settings = await api('/api/admin/teya-settings', { cache: 'no-store' })
  return [
    header('Platby Teya', 'Online platba kartou při objednání.', button('Obnovit', renderPage)),
    teyaSettingsPanel(settings)
  ]
}

function teyaSettingsPanel(settings) {
  const statusText = settings.enabled ? 'Zákazníci mohou platit online.' : 'Online platba je pro nové objednávky vypnutá.'
  const environment = { production: 'Produkce', staging: 'Testovací prostředí' }[settings.environment]
  const status = el('p', { role: 'status' }, environment ? el('strong', {}, environment + '. ') : null, statusText)
  if (!settings.managed) {
    return el('section', { class: 'panel settings-panel' }, status,
      el('p', { class: 'hint' }, 'Úpravy prostřednictvím administrace nejsou na tomto serveru povolené. Nastavení může změnit správce serveru.'))
  }

  const portal = settings.environment === 'staging' ? 'https://business.teya.xyz' : 'https://business.teya.com'
  const storeLocked = settings.store_locked || settings.enabled
  const storeHint = storeLocked
    ? 'Store ID je uzamčené. Po prvním pokusu o platbu zůstane uzamčené i při vypnutých platbách.'
    : 'Zkopírujte Store ID vybrané provozovny z portálu Teya.'
  const setup = el('p', { class: 'section-note' },
    'V portálu Teya vyberte svou provozovnu. V sekci Integrations vytvořte přístupové údaje pro e-commerce a zaregistrujte níže uvedenou adresu webhooku pro událost payment.succeeded.v1. ',
    el('a', { href: portal, target: '_blank', rel: 'noopener noreferrer' }, 'Otevřít portál Teya'))
  const webhook = field('Adresa webhooku', 'webhook_url', settings.webhook_url, { readonly: true })
  const form = el('form', {
    class: 'panel settings-panel', autocomplete: 'off',
    onsubmit: event => saveForm(event, async data => {
      notice.hidden = true
      form.querySelector('[data-form-error]')?.remove()
      const inputs = form.querySelectorAll('input, textarea')
      for (const input of inputs) input.disabled = true
      try {
        const updated = await api('/api/admin/teya-settings', {
          method: 'PUT',
          body: JSON.stringify({
            version: settings.version,
            store_id: data.get('store_id').trim(),
            client_id: data.get('client_id').trim(),
            client_secret: data.get('client_secret'),
            webhook_public_key: data.get('webhook_public_key'),
            enabled: data.has('enabled')
          })
        })
        form.reset()
        if (form.isConnected) {
          form.replaceWith(teyaSettingsPanel(updated))
          notify('Nastavení plateb Teya bylo uloženo.')
        }
      } finally {
        for (const input of inputs) input.disabled = false
        updateRequirements()
      }
    })
  }, status, setup, webhook,
  el('div', { class: 'form-grid' },
    field('Store ID', 'store_id', settings.store_id, {
      required: true, readonly: storeLocked, spellcheck: 'false', hint: storeHint
    }),
    field('Client ID', 'client_id', settings.client_id, { required: true, spellcheck: 'false' })),
  field('Client Secret', 'client_secret', '', {
    type: 'password', autocomplete: 'off', required: !settings.configured,
    hint: settings.configured ? 'Při změně Client ID zadejte nový Client Secret. Prázdné pole zachová dosavadní tajemství.' : 'Vložte tajný údaj vytvořený pro e-commerce API.'
  }),
  field('Veřejný klíč webhooku (PEM)', 'webhook_public_key', '', {
    kind: 'textarea', rows: 4, spellcheck: 'false', required: !settings.configured,
    hint: settings.configured ? 'Prázdné pole zachová uložený klíč. Nový klíč po uložení okamžitě nahradí předchozí.' : 'Zkopírujte celý klíč z nastavení webhooku včetně řádků BEGIN PUBLIC KEY a END PUBLIC KEY.'
  }),
  field('Nabízet online platbu zákazníkům', 'enabled', settings.enabled, { type: 'checkbox' }),
  el('p', { class: 'hint' }, 'Při zapnutí server ověří přihlášení k API Teya. Po vypnutí se rozpracované platby dále kontrolují.'),
  el('p', { class: 'hint', id: 'teya-store-change', role: 'status', hidden: true },
    'Pro opravu Store ID vyplňte Client Secret a veřejný klíč webhooku pro novou provozovnu. Po uložení budete moci online platbu zapnout.'),
  el('div', { class: 'actions' }, el('button', { type: 'submit', class: 'button primary' }, 'Uložit nastavení')))
  function updateRequirements() {
    const changedStore = settings.configured && form.elements.store_id.value.trim() !== settings.store_id
    form.elements.client_secret.required = !settings.configured || changedStore || form.elements.client_id.value.trim() !== settings.client_id
    form.elements.webhook_public_key.required = !settings.configured || changedStore
    form.elements.enabled.disabled = changedStore
    form.querySelector('#teya-store-change').hidden = !changedStore
    if (changedStore) form.elements.enabled.checked = false
  }
  form.elements.client_id.addEventListener('input', updateRequirements)
  form.elements.store_id.addEventListener('input', updateRequirements)
  return form
}
