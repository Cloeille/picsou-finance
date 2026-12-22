import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { Banner } from '@astryxdesign/core/Banner'
import { Button } from '@astryxdesign/core/Button'
import { CheckboxInput } from '@astryxdesign/core/CheckboxInput'
import { Dialog } from '@astryxdesign/core/Dialog'
import { FileInput } from '@astryxdesign/core/FileInput'
import { Selector, type SelectorOptionType } from '@astryxdesign/core/Selector'
import { Table, proportional, type TableColumn } from '@astryxdesign/core/Table'
import { Text } from '@astryxdesign/core/Text'
import { DialogActions, DialogLayout } from '@/components/shared/DialogForm'
import { extractErrorMessage } from '@/lib/errors'
import type {
  ColumnMappingDto,
  CsvDialectDto,
  TransactionImportMode,
  TransactionImportPreviewResponse,
  TransactionImportResultResponse,
} from '@/types/api'
import { usePreviewImport, useExecuteImport } from '@/features/accounts/hooks'

interface ImportTransactionsModalProps {
  open: boolean
  onOpenChange: (open: boolean) => void
  accountId: number
}

type MappingField = keyof ColumnMappingDto
const MAPPING_FIELDS: Record<TransactionImportMode, { key: MappingField; optional: boolean }[]> = {
  TRADES: [
    { key: 'date', optional: false },
    { key: 'side', optional: true },
    { key: 'tickerOrIsin', optional: false },
    { key: 'name', optional: true },
    { key: 'quantity', optional: false },
    { key: 'unitPrice', optional: true },
    { key: 'fees', optional: true },
    { key: 'currency', optional: true },
    { key: 'amount', optional: true },
  ],
  // Either one signed amount or debit + credit, so each of the three is optional on its own.
  CASH: [
    { key: 'date', optional: false },
    { key: 'description', optional: true },
    { key: 'amount', optional: true },
    { key: 'debit', optional: true },
    { key: 'credit', optional: true },
    { key: 'currency', optional: true },
  ],
}

/** The Selector's value for a field no column feeds: Astryx options need one, and no index is empty. */
const NO_COLUMN = 'none'

const DATE_FORMATS = ['yyyy-MM-dd', 'dd/MM/yyyy', 'MM/dd/yyyy', 'dd.MM.yyyy', 'dd-MM-yyyy']

/** One line of the file's sample, keyed for the Table. */
type SampleRow = { key: string; cells: string[] }

export function ImportTransactionsModal({ open, onOpenChange, accountId }: ImportTransactionsModalProps) {
  return (
    <Dialog isOpen={open} onOpenChange={onOpenChange} width={720} padding={6} purpose="form">
      {/* Mounted per opening: each import starts again from the file. */}
      {open && <ImportWizard accountId={accountId} onOpenChange={onOpenChange} />}
    </Dialog>
  )
}

/**
 * Three steps in one dialog: the file, how to read it, then what was imported. Each returns the
 * same DialogLayout, so the dialog keeps its frame and only the content and actions change.
 */
function ImportWizard({ accountId, onOpenChange }: { accountId: number; onOpenChange: (o: boolean) => void }) {
  const { t } = useTranslation()
  const [file, setFile] = useState<File | null>(null)
  const [error, setError] = useState<string | null>(null)

  const [preview, setPreview] = useState<TransactionImportPreviewResponse | null>(null)
  const [mapping, setMapping] = useState<ColumnMappingDto | null>(null)
  const [dialect, setDialect] = useState<CsvDialectDto | null>(null)
  const [hasHeaderRow, setHasHeaderRow] = useState(true)
  const [feesIncluded, setFeesIncluded] = useState(false)
  const [invertSign, setInvertSign] = useState(false)
  const [result, setResult] = useState<TransactionImportResultResponse | null>(null)
  // Import is never greyed out: pressed with no amount column, it says so under the field.
  const [attempted, setAttempted] = useState(false)

  const previewMutation = usePreviewImport(accountId)
  const executeMutation = useExecuteImport(accountId)
  const close = () => onOpenChange(false)

  async function handleFile(chosen: File | null) {
    setFile(chosen)
    setError(null)
    if (!chosen) return
    try {
      const res = await previewMutation.mutateAsync(chosen)
      setPreview(res)
      setMapping(res.suggestedMapping)
      setDialect(res.dialect)
      setHasHeaderRow(res.hasHeaderRow)
    } catch (err) {
      setError(extractErrorMessage(err, t('common.error')))
    }
  }

  async function handleImport() {
    if (!preview || !mapping || !dialect) return
    setError(null)
    try {
      const res = await executeMutation.mutateAsync({
        fileToken: preview.fileToken,
        mapping,
        dialect,
        hasHeaderRow,
        feesIncludedInAmount: feesIncluded,
        invertSign,
      })
      setResult(res)
    } catch (err) {
      setError(extractErrorMessage(err, t('common.error')))
    }
  }

  const columns = useMemo(() => preview?.detectedColumns ?? [], [preview])
  const columnOptions = useMemo<SelectorOptionType[]>(() => [
    { value: NO_COLUMN, label: t('import.none') },
    { type: 'divider' },
    ...columns.map((c, i) => ({ value: String(i), label: c })),
  ], [columns, t])
  const sampleColumns = useMemo<TableColumn<SampleRow>[]>(() => columns.map((c, i) => ({
    key: String(i),
    header: c,
    // Wide enough for a whole date or amount; a long label is cut, and the row scrolls.
    width: proportional(1, { minWidth: 120 }),
    renderCell: (row: SampleRow) => <Text type="supporting" color="secondary">{row.cells[i] ?? ''}</Text>,
  })), [columns])
  const sampleRows = useMemo<SampleRow[]>(
    () => (preview?.sampleRows ?? []).map((cells, i) => ({ key: String(i), cells })),
    [preview],
  )

  // --- Step 3: result ---
  if (result) {
    return (
      <DialogLayout
        step="result"
        title={t('import.title')}
        onClose={close}
        footer={
          <DialogActions>
            <Button label={t('common.done')} variant="primary" onClick={close} className="picsou-touch-hit" />
          </DialogActions>
        }
      >
        <Banner
          status="success"
          title={t('import.rowsImported', { count: result.imported })}
          description={result.duplicates > 0 ? t('import.rowsDuplicate', { count: result.duplicates }) : undefined}
        />
        {result.skipped > 0 && (
          // Not collapsible: the rows and their reason are what the member reads this for.
          <Banner status="warning" title={t('import.rowsSkipped', { count: result.skipped })} collapsible={false}>
            <ul className="max-h-40 space-y-1 overflow-y-auto">
              {result.errors.map((e, i) => (
                <li key={i}>
                  <Text type="supporting">
                    {t('common.labelColon', { label: t('import.rowLabel', { row: e.rowNumber }) })} {e.message}
                  </Text>
                </li>
              ))}
            </ul>
          </Banner>
        )}
      </DialogLayout>
    )
  }

  // --- Step 1: the file ---
  if (!preview) {
    return (
      <DialogLayout
        step="file"
        title={t('import.title')}
        onClose={close}
        footer={
          <DialogActions>
            <Button label={t('common.cancel')} variant="secondary" onClick={close} className="picsou-touch-hit" />
          </DialogActions>
        }
      >
        <FileInput
          label={t('import.file')}
          isLabelHidden
          mode="dropzone"
          accept=".csv,text/csv"
          value={file}
          onChange={(chosen) => void handleFile(Array.isArray(chosen) ? (chosen[0] ?? null) : chosen)}
          placeholder={t('import.uploadHint')}
          isLoading={previewMutation.isPending}
          status={error ? { type: 'error', message: error } : undefined}
        />
      </DialogLayout>
    )
  }

  // --- Step 2: how to read it ---
  const mode = preview.mode
  const missingAmount = mode === 'CASH' && mapping != null
    && mapping.amount == null && mapping.debit == null && mapping.credit == null
  const setField = (key: MappingField, value: string) =>
    setMapping(m => (m ? { ...m, [key]: value === NO_COLUMN ? null : Number(value) } : m))

  return (
    <DialogLayout
      step="mapping"
      title={t('import.title')}
      subtitle={file?.name}
      onClose={close}
      error={error}
      footer={
        <DialogActions>
          <Button
            label={t('import.back')}
            variant="secondary"
            onClick={() => { setPreview(null); setFile(null); setError(null); setAttempted(false) }}
            className="picsou-touch-hit"
          />
          <Button
            label={t('import.import')}
            variant="primary"
            onClick={() => (missingAmount ? setAttempted(true) : void handleImport())}
            isLoading={executeMutation.isPending}
            className="picsou-touch-hit"
          />
        </DialogActions>
      }
    >
      <section aria-labelledby="import-options" className="flex flex-col gap-3">
        <Text id="import-options" weight="semibold">{t('import.options')}</Text>
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-3">
          <Selector
            label={t('import.delimiter')}
            width="100%"
            presentation="adaptive"
            options={[
              { value: ',', label: t('import.delimiterComma') },
              { value: ';', label: t('import.delimiterSemicolon') },
              { value: '\t', label: t('import.delimiterTab') },
            ]}
            value={dialect?.delimiter ?? ','}
            onChange={value => setDialect(d => (d ? { ...d, delimiter: value } : d))}
          />
          <Selector
            label={t('import.decimal')}
            width="100%"
            presentation="adaptive"
            options={[
              { value: 'DOT', label: '1.23' },
              { value: 'COMMA', label: '1,23' },
            ]}
            value={dialect?.decimal ?? 'DOT'}
            onChange={value => setDialect(d => (d ? { ...d, decimal: value as 'DOT' | 'COMMA' } : d))}
          />
          <Selector
            label={t('import.dateFormat')}
            width="100%"
            presentation="adaptive"
            options={DATE_FORMATS.map(f => ({ value: f, label: f }))}
            value={dialect?.dateFormat ?? 'yyyy-MM-dd'}
            onChange={value => setDialect(d => (d ? { ...d, dateFormat: value } : d))}
          />
        </div>
      </section>

      <section aria-labelledby="import-mapping" className="flex flex-col gap-3">
        <div className="flex flex-col gap-1">
          <Text id="import-mapping" weight="semibold">{t('import.mapColumns')}</Text>
          {mode === 'CASH' && <Text type="supporting" color="secondary">{t('import.cashHint')}</Text>}
        </div>
        <div className="grid grid-cols-1 items-start gap-4 sm:grid-cols-3">
          {MAPPING_FIELDS[mode].map(({ key, optional }) => (
            <Selector
              key={key}
              label={t(`import.field.${key}`)}
              isOptional={optional}
              width="100%"
              presentation="adaptive"
              options={columnOptions}
              value={mapping?.[key] != null ? String(mapping[key]) : NO_COLUMN}
              onChange={value => setField(key, value)}
              status={key === 'amount' && attempted && missingAmount
                ? { type: 'error', message: t('import.amountMissing') }
                : undefined}
            />
          ))}
        </div>
        {mode === 'TRADES' ? (
          <CheckboxInput label={t('import.feesIncluded')} value={feesIncluded} onChange={setFeesIncluded} />
        ) : (
          <CheckboxInput label={t('import.invertSign')} value={invertSign} onChange={setInvertSign} />
        )}
      </section>

      <section aria-labelledby="import-preview" className="flex min-w-0 flex-col gap-3">
        <Text id="import-preview" weight="semibold">
          {t('import.previewTitle', { rows: t('import.rowsTotal', { count: preview.totalRows }) })}
        </Text>
        {/* The Table reaches the dialog's edges by itself, its first and last cells padded like the
            fields above, and scrolls sideways when the file has more columns than fit. */}
        <Table<SampleRow>
          data={sampleRows}
          columns={sampleColumns}
          idKey="key"
          density="compact"
          dividers="rows"
          textOverflow="truncate"
        />
      </section>
    </DialogLayout>
  )
}
