import { useRef, useState } from 'react'
import { Button } from '@astryxdesign/core/Button'
import { Icon } from '@astryxdesign/core/Icon'
import { Text } from '@astryxdesign/core/Text'
import { UploadSimple } from '@phosphor-icons/react'
import { cn } from '@/lib/utils'

interface FileDropZoneProps {
  title: string
  hint: string
  /** The button's label: on a phone, where nothing is dragged, it is the way in. */
  chooseLabel: string
  /** File extensions or types the picker offers, as the input's `accept`. */
  accept: string
  /** Names the hidden file input, which has no visible label of its own. */
  inputLabel?: string
  disabled?: boolean
  onFile: (file: File) => void
}

/**
 * A dashed zone that takes a dropped file, with a button that opens the file picker. The imports
 * (Finary, HomeBank) share it so a file is asked for the same way everywhere.
 *
 * The input is emptied after each pick, so picking the same file again (after fixing a password,
 * say) still reports it. A drop while `disabled` is ignored, as a click would be.
 */
export function FileDropZone({ title, hint, chooseLabel, accept, inputLabel, disabled = false, onFile }: FileDropZoneProps) {
  const inputRef = useRef<HTMLInputElement>(null)
  const [dragOver, setDragOver] = useState(false)

  return (
    <div
      className={cn(
        'flex flex-col items-center justify-center gap-3 rounded-xl border-2 border-dashed p-6 text-center transition-colors',
        dragOver ? 'border-primary bg-primary/5' : 'border-muted-foreground/25',
      )}
      onDragOver={(event) => {
        event.preventDefault()
        if (!disabled) setDragOver(true)
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={(event) => {
        event.preventDefault()
        setDragOver(false)
        const file = event.dataTransfer.files?.[0]
        if (file && !disabled) onFile(file)
      }}
    >
      <span aria-hidden className="flex text-muted-foreground"><Icon icon={UploadSimple} size="md" /></span>
      <div className="flex flex-col gap-1">
        <Text weight="medium">{title}</Text>
        <Text type="supporting" color="secondary">{hint}</Text>
      </div>
      <Button
        label={chooseLabel}
        icon={<Icon icon={UploadSimple} />}
        variant="secondary"
        isDisabled={disabled}
        onClick={() => inputRef.current?.click()}
      />
      <input
        ref={inputRef}
        type="file"
        accept={accept}
        aria-label={inputLabel}
        className="hidden"
        disabled={disabled}
        onChange={(event) => {
          const file = event.target.files?.[0]
          if (file) onFile(file)
          event.target.value = ''
        }}
      />
    </div>
  )
}
