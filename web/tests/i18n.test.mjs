import assert from 'node:assert/strict'
import test from 'node:test'
import { destinationName, readLang } from '../src/lib/i18n.ts'

test('readLang defaults to English when unset and preserves saved preferences', () => {
  assert.equal(readLang(null), 'en')
  assert.equal(readLang(''), 'en')
  assert.equal(readLang('en'), 'en')
  assert.equal(readLang('fr'), 'fr')
  assert.equal(readLang('de'), 'en')
})

test('destinationName localizes built-in local disk without touching custom names', () => {
  assert.equal(destinationName({ id: 'local', kind: 'local', name: 'Disque local' }, 'en'), 'Local disk')
  assert.equal(destinationName({ id: 'local', kind: 'local', name: 'Local disk' }, 'en'), 'Local disk')
  assert.equal(destinationName({ id: 'local', kind: 'local', name: 'Local disk' }, 'fr'), 'Disque local')
  assert.equal(destinationName({ id: 'local', kind: 'local', name: 'Disque local' }, 'fr'), 'Disque local')
  // User-defined destination names must never be translated or overwritten.
  assert.equal(destinationName({ id: 'nas', kind: 'nas', name: 'Disque local' }, 'en'), 'Disque local')
  assert.equal(destinationName({ id: 'nas', kind: 'nas', name: 'NAS Salon' }, 'en'), 'NAS Salon')
})
