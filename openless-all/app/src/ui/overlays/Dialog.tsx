import { forwardRef, type ButtonHTMLAttributes, type HTMLAttributes, type ReactNode } from 'react';
import { Button } from '../controls/Button';
import { Modal, type ModalProps } from './Modal';
import './dialog.css';

export type DialogLayout = 'standard' | 'terms' | 'decision';

/** Structured dialogs share the viewport portal, stack, focus ownership and motion with Modal. */
export function Dialog({
  children,
  layout = 'standard',
  cardClassName,
  overlayClassName,
  width,
  ...props
}: ModalProps & { layout?: DialogLayout }) {
  const originLayout = layout !== 'standard';
  return (
    <Modal
      {...props}
      width={width ?? (layout === 'terms' ? 'min(512px, 100%)' : layout === 'decision' ? 'min(400px, 100%)' : undefined)}
      cardClassName={['ol-structured-dialog', `ol-structured-dialog--${layout}`, cardClassName].filter(Boolean).join(' ')}
      overlayClassName={[originLayout && 'ol-dialog-overlay--origin', overlayClassName].filter(Boolean).join(' ')}
      motionVariant={props.motionVariant ?? 'pop'}
    >
      {children}
    </Modal>
  );
}

export function DialogHeader({ children, ...props }: HTMLAttributes<HTMLElement>) {
  return (
    <header {...props} className={`ol-dialog-header ${props.className ?? ''}`}>
      {children}
    </header>
  );
}
export function DialogBody({ children, ...props }: HTMLAttributes<HTMLDivElement>) {
  return (
    <div {...props} className={`ol-dialog-body ${props.className ?? ''}`}>
      {children}
    </div>
  );
}
export function DialogFooter({ children, ...props }: HTMLAttributes<HTMLElement>) {
  return (
    <footer {...props} className={`ol-dialog-footer ${props.className ?? ''}`}>
      {children}
    </footer>
  );
}
type DialogActionProps = ButtonHTMLAttributes<HTMLButtonElement> & {
  tone?: 'primary' | 'danger' | 'neutral';
  children: ReactNode;
};

export const DialogAction = forwardRef<HTMLButtonElement, DialogActionProps>(function DialogAction({
  tone = 'primary',
  children,
  className,
  ...props
}, ref) {
  return (
    <Button
      {...props}
      ref={ref}
      variant={tone === 'neutral' ? 'secondary' : 'primary'}
      tone={tone === 'danger' ? 'danger' : undefined}
      className={['ol-dialog-action', `ol-dialog-action--${tone}`, className].filter(Boolean).join(' ')}
    >
      {children}
    </Button>
  );
});
