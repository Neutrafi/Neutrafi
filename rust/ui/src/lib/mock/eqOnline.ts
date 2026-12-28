import { ApiError } from '../api'
import { loadMockConfig } from './mockConfig'
import { clone, fakeSha256, parseHeadphoneCorrection, parseMockApo } from './mockParse'
import type { OnlineCorrection, OnlineHit, OnlineHeadphoneKind, OnlineSource } from '../eqOnlineApi'
import type { EqImport, HeadphoneCorrection } from '../../types'

const OPRA: OnlineSource = {
  id: 'opra',
  name: 'OPRA by Roon',
  homepage: 'https://github.com/opra-project/OPRA',
  description:
    'OPRA is an open, community-maintained directory of headphones and corrections for them.',
  licenceName: 'CC BY-SA 4.0',
  licenceUrl: 'https://creativecommons.org/licenses/by-sa/4.0/',
  headphones: null,
}

interface MockProduct {
  id: string
  vendor: string
  model: string
  kind: OnlineHeadphoneKind
  corrections: Array<{
    id: string
    author: string
    details: string
    link: string | null
    text: string
  }>
}

const PRODUCTS: MockProduct[] = [
  {
    id: 'mock-hd-650',
    vendor: 'Sennheiser',
    model: 'HD 650',
    kind: 'overEar',
    corrections: [
      {
        id: 'mock-hd650-harman',
        author: 'oratory1990',
        details: 'Harman Target',
        link: 'https://example.test/hd650-harman.pdf',
        text: 'Preamp: -5.8 dB\nFilter 1: ON LSC Fc 105 Hz Gain 5.5 dB Q 0.71\nFilter 2: ON PK Fc 1900 Hz Gain -3.2 dB Q 1.8\nFilter 3: ON PK Fc 6000 Hz Gain -2.1 dB Q 4.2\nFilter 4: ON HSC Fc 10000 Hz Gain -1.2 dB Q 0.7\n',
      },
      {
        id: 'mock-hd650-graphic',
        author: 'oratory1990',
        details: 'Harman Target • 10 Band Graphic EQ',
        link: null,
        text: 'Preamp: -5.0 dB\nFilter 1: ON PK Fc 125 Hz Gain 3.4 dB Q 1.4\nFilter 2: ON PK Fc 1000 Hz Gain -0.8 dB Q 1.4\nFilter 3: ON PK Fc 4000 Hz Gain 1.1 dB Q 1.4\n',
      },
      {
        id: 'mock-hd650-autoeq-oratory',
        author: 'AutoEQ',
        details: 'Measured by oratory1990',
        link: null,
        text: 'Preamp: -6.0 dB\nFilter 1: ON LSC Fc 110 Hz Gain 5.8 dB Q 0.7\nFilter 2: ON PK Fc 2200 Hz Gain -2.9 dB Q 2.1\nFilter 3: ON HSC Fc 9000 Hz Gain -1.5 dB Q 0.7\n',
      },
      {
        id: 'mock-hd650-autoeq-crinacle',
        author: 'AutoEQ',
        details: 'Measured by crinacle',
        link: null,
        text: 'Preamp: -5.4 dB\nFilter 1: ON LSC Fc 100 Hz Gain 5.1 dB Q 0.7\nFilter 2: ON PK Fc 3000 Hz Gain -2.5 dB Q 2.4\n',
      },
    ],
  },
  {
    id: 'mock-wh-1000xm5',
    vendor: 'Sony',
    model: 'WH-1000XM5',
    kind: 'overEar',
    corrections: [
      {
        id: 'mock-xm5-harman',
        author: 'oratory1990',
        details: 'Harman Target',
        link: null,
        text: 'Preamp: -4.6 dB\nFilter 1: ON LSC Fc 120 Hz Gain 4.2 dB Q 0.7\nFilter 2: ON PK Fc 1200 Hz Gain -1.7 dB Q 2.0\nFilter 3: ON PK Fc 5200 Hz Gain -2.4 dB Q 3.5\n',
      },
      {
        id: 'mock-xm5-crinacle',
        author: 'AutoEQ',
        details: 'Measured by crinacle',
        link: 'https://example.test/xm5-crinacle.pdf',
        text: 'Preamp: -4.2 dB\nFilter 1: ON LSC Fc 100 Hz Gain 3.9 dB Q 0.7\nFilter 2: ON PK Fc 2800 Hz Gain -2.2 dB Q 2.6\n',
      },
    ],
  },
  {
    id: 'mock-airpods-pro',
    vendor: 'Apple',
    model: 'AirPods Pro',
    kind: 'inEar',
    corrections: [
      {
        id: 'mock-airpods-autoeq',
        author: 'AutoEQ',
        details: 'Measured by oratory1990',
        link: null,
        text: 'Preamp: -3.4 dB\nFilter 1: ON LSC Fc 90 Hz Gain 3.1 dB Q 0.7\nFilter 2: ON PK Fc 3400 Hz Gain -1.8 dB Q 2.8\n',
      },
    ],
  },
]

let downloaded = false

function refuseOffline(): void {
  if (!loadMockConfig().eq.online_search) {
    throw new ApiError({
      code: 'eq.online.off',
      message:
        'Online headphone search is off. Turn it on in Settings › Privacy, then search again.',
    })
  }
}

function fold(value: string): string {
  return value.normalize('NFD').replace(/\p{M}/gu, '').toLowerCase()
}

function foldAlnum(value: string): string {
  return fold(value).replace(/[^\p{L}\p{N}]/gu, '')
}

function hitOf(product: MockProduct): OnlineHit {
  return {
    id: product.id,
    vendor: product.vendor,
    model: product.model,
    kind: product.kind,
    corrections: product.corrections.length,
  }
}

function productOf(id: unknown): MockProduct {
  const product = PRODUCTS.find((item) => item.id === id)
  if (!product) {
    throw new ApiError({
      code: 'eq.online.unknown_headphone',
      message: 'This headphone is no longer in the list. Search again.',
    })
  }
  return product
}

function previewOf(correction: HeadphoneCorrection, text: string): EqImport {
  return {
    format: 'autoEq',
    formatLabel: 'AutoEQ ParametricEQ',
    sha256: fakeSha256(text),
    eq: parseMockApo(text),
    filterCount: correction.bands.length,
    pointCount: 0,
    maxFilters: 16,
    overBudget: false,
    skipped: [],
    changed: [],
    correction,
    measured: false,
    correctionError: null,
  }
}

function correctionOf(
  product: MockProduct,
  entry: MockProduct['corrections'][number],
): OnlineCorrection {
  const source = `${entry.author} · OPRA`
  const parsed = parseHeadphoneCorrection(entry.text, `${product.vendor} ${product.model}`)
  const correction: HeadphoneCorrection = { ...parsed, source }
  const preview = previewOf(correction, entry.text)
  return {
    id: entry.id,
    author: entry.author,
    details: entry.details,
    link: entry.link,
    correction: clone(correction),
    preview: clone(preview),
  }
}

export const eqOnlineCommands: Record<string, (args: Record<string, unknown>) => unknown> = {
  eq_online_sources: () => [
    {
      ...OPRA,
      headphones: downloaded ? PRODUCTS.length : null,
    },
  ],
  eq_online_prepare: () => {
    refuseOffline()
    downloaded = true
    return null
  },
  eq_online_search: (args) => {
    refuseOffline()
    downloaded = true
    // As in the app, spaces and hyphens do not count.
    const words = String(args.query ?? '')
      .split(/\s+/)
      .map(foldAlnum)
      .filter(Boolean)
    if (words.length === 0) return []
    return PRODUCTS.filter((product) => {
      const name = foldAlnum(`${product.vendor} ${product.model}`)
      return words.every((word) => name.includes(word))
    }).map(hitOf)
  },
  eq_online_match: (args) => {
    // Like the app, match only against a list that was downloaded before.
    if (!downloaded) return null
    const device = foldAlnum(String(args.deviceName ?? ''))
    let best: { product: MockProduct; length: number } | null = null
    let tied = false
    for (const product of PRODUCTS) {
      const key = foldAlnum(product.model)
      const length = [...key].length
      if (length < 5 || !device.includes(key)) continue
      if (!best || length > best.length) {
        best = { product, length }
        tied = false
      } else if (length === best.length && best.product.id !== product.id) {
        tied = true
      }
    }
    return best && !tied ? hitOf(best.product) : null
  },
  eq_online_open_link: (args) => {
    const entry = PRODUCTS.flatMap((product) => product.corrections).find(
      (item) => item.id === args.correctionId,
    )
    if (!entry?.link) {
      throw new ApiError({
        code: 'eq.online.no_link',
        message: 'This correction has no page to open.',
      })
    }
  },
  eq_online_corrections: (args) => {
    refuseOffline()
    const product = productOf(args.headphoneId)
    return product.corrections.map((entry) => correctionOf(product, entry))
  },
}
