'use strict'

async function teyaSettingsPage() {
  const settings = await api('/api/admin/teya-settings', { cache: 'no-store' })
  return [
    header('Platby Teya', 'Online platba kartou při objednání.', el('div', { class: 'actions payment-settings-actions' },
      el('a', { class: 'button', href: '#settings' }, 'Platby při převzetí a osobní odběr'),
      button('Obnovit', renderPage))),
    teyaSettingsPanel(settings)
  ]
}

function teyaSettingsPanel(settings, environment = settings.environment) {
  const environments = { staging: 'Testovací prostředí', production: 'Produkce' }
  const status = el('p', { role: 'status' }, settings.enabled
    ? 'Nové platby nyní používají prostředí „' + environments[settings.environment] + '“.'
    : 'Online platba je pro nové objednávky vypnutá.')
  if (!settings.managed) {
    return el('section', { class: 'panel settings-panel' }, status,
      el('p', { class: 'hint' }, 'Úpravy prostřednictvím administrace nejsou na tomto serveru povolené. Nastavení může změnit správce serveru.'))
  }

  const current = environment === settings.environment
  const profile = current ? settings : (settings.profiles?.[environment] || {})
  const active = current && settings.enabled
  const staging = environment === 'staging'
  const portal = staging ? 'https://business.teya.xyz' : 'https://business.teya.com'
  const storeLocked = profile.store_locked || active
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
      const inputs = form.querySelectorAll('input, textarea, select')
      for (const input of inputs) input.disabled = true
      try {
        const updated = await api('/api/admin/teya-settings', {
          method: 'PUT',
          body: JSON.stringify({
            version: settings.version,
            environment: data.get('environment'),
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
  }, status, selectField('Prostředí Teya', 'environment', Object.entries(environments), environment), setup, webhook,
  el('div', { class: 'form-grid' },
    field('Store ID', 'store_id', profile.store_id, {
      required: true, readonly: storeLocked, spellcheck: 'false', hint: storeHint
    }),
    field('Client ID', 'client_id', profile.client_id, { required: true, spellcheck: 'false' })),
  field('Client Secret', 'client_secret', '', {
    type: 'password', autocomplete: 'off', required: !profile.configured,
    hint: profile.configured ? 'Při změně Client ID zadejte nový Client Secret. Prázdné pole zachová dosavadní tajemství.' : 'Vložte tajný údaj vytvořený pro e-commerce API.'
  }),
  field('Veřejný klíč webhooku', 'webhook_public_key', '', {
    kind: 'textarea', rows: 4, spellcheck: 'false', required: !profile.configured,
    hint: profile.configured ? 'Prázdné pole zachová uložený klíč. Nový klíč po uložení okamžitě nahradí předchozí.' : 'Vložte klíč tak, jak ho zobrazuje portál Teya. Může to být samotný řetězec Base64 nebo celý blok PEM.'
  }),
  field(staging ? 'Zapnout testovací platby' : 'Nabízet online platbu zákazníkům', 'enabled', active, { type: 'checkbox' }),
  staging ? el('p', { class: 'hint' }, 'Na produkčním webu můžete testovací platbu vyzkoušet jen v prohlížeči, ve kterém jste přihlášení jako správce.') : null,
  !current && settings.enabled ? el('p', { class: 'hint' }, 'Po uložení se nové platby budou řídit vybraným prostředím. Pokud platby nezaškrtnete, vypnou se.') : null,
  el('p', { class: 'hint' }, 'Při zapnutí server ověří přihlášení k API Teya. Po vypnutí se rozpracované platby dále kontrolují.'),
  el('p', { class: 'hint', id: 'teya-store-change', role: 'status', hidden: true },
    'Pro opravu Store ID vyplňte Client Secret a veřejný klíč webhooku pro novou provozovnu. Po uložení budete moci online platbu zapnout.'),
  el('div', { class: 'actions' }, el('button', { type: 'submit', class: 'button primary' }, 'Uložit nastavení')))
  function updateRequirements() {
    const changedStore = profile.configured && form.elements.store_id.value.trim() !== profile.store_id
    form.elements.client_secret.required = !profile.configured || changedStore || form.elements.client_id.value.trim() !== profile.client_id
    form.elements.webhook_public_key.required = !profile.configured || changedStore
    form.elements.enabled.disabled = changedStore
    form.querySelector('#teya-store-change').hidden = !changedStore
    if (changedStore) form.elements.enabled.checked = false
  }
  form.elements.client_id.addEventListener('input', updateRequirements)
  form.elements.store_id.addEventListener('input', updateRequirements)
  form.elements.environment.addEventListener('change', event => {
    const next = teyaSettingsPanel(settings, event.target.value)
    form.replaceWith(next)
    next.elements.environment.focus()
  })
  return form
}
