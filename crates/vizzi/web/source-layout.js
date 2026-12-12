import {planReflow} from './reflow.js';
import {copySourceSelection, renderReflowText, renderStyledText} from './reflow-text.js';

const noMargin = {bytes: 0, columns: 0};
const originalLine = () => null;

function measurementFont(style) {
    return `${style.fontStyle} ${style.fontWeight} ${style.fontSize} ${style.fontFamily}`;
}

function measureCode(context, font, fontSize) {
    if (context) {
        context.font = font;
        context.fontKerning = 'none';
    }
    const width = text => context ? context.measureText(text).width : text.length * parseFloat(fontSize) * .6;
    const tab = width('    ');
    return text => {
        let result = 0;
        const parts = text.split('\t');
        for (const [index, part] of parts.entries()) {
            result += width(part);
            if (index < parts.length - 1) result = (Math.floor(result / tab) + 1) * tab;
        }
        return result;
    };
}

function samePlan(before, after) {
    if (before === after) return true;
    if (!before || !after || before.length !== after.length) return false;
    return before.every((segment, index) => {
        const next = after[index];
        return segment.start === next.start && segment.end === next.end && segment.indent === next.indent;
    });
}

// Views supply mounted rows in source order and own their geometry.
export class SourceLayout {
    #element;
    #context;
    #plans = new WeakMap();
    #rendered = new WeakMap();
    #enabled;
    #renderText;
    #decorate;
    #update;
    #resize;
    #frame = null;
    #pending = false;
    #selectionChanged;
    #copy;

    constructor(element, {rows, update, reflow = true, collapseWrapSpace = false, decorate, observe = []}) {
        this.#element = element;
        this.#update = update;
        this.#enabled = reflow;
        this.#decorate = decorate;
        this.#renderText = reflow
            ? (text, line, plan, margin) => renderReflowText(text, line, plan, {...margin, collapseWrapSpace})
            : renderStyledText;
        const {ownerDocument: document} = element;
        this.#resize = new document.defaultView.ResizeObserver(() => this.schedule());
        for (const target of [element, ...observe]) this.#resize.observe(target);
        if (reflow) {
            try {
                this.#context = document.createElement('canvas').getContext('2d');
            } catch {
                this.#context = null;
            }
            this.#selectionChanged = () => {
                if (this.#pending && !this.selected()) {
                    this.#pending = false;
                    this.schedule();
                }
            };
            this.#copy = event => copySourceSelection(element, rows(), event);
            document.addEventListener('selectionchange', this.#selectionChanged);
            document.addEventListener('copy', this.#copy);
        }
    }

    get reflowEnabled() {
        return this.#enabled;
    }

    setReflow(enabled) {
        if (this.#enabled === enabled) return false;
        this.#enabled = enabled;
        return true;
    }

    schedule() {
        if (!this.#resize || this.#frame !== null) return;
        this.#frame = this.#element.ownerDocument.defaultView.requestAnimationFrame(() => {
            this.#frame = null;
            this.#update();
        });
    }

    selected() {
        const selection = this.#element.ownerDocument.getSelection();
        if (!selection || selection.isCollapsed) return false;
        for (let index = 0; index < selection.rangeCount; index++) {
            if (selection.getRangeAt(index).intersectsNode(this.#element)) return true;
        }
        return false;
    }

    defer(shouldDefer = () => true) {
        this.#pending = Boolean(this.#selectionChanged) && this.selected() && shouldDefer();
        return this.#pending;
    }

    measure(style) {
        return measureCode(this.#context, measurementFont(style), style.fontSize);
    }

    render(rows, {
        style = this.#element.ownerDocument.defaultView.getComputedStyle(this.#element),
        width = this.#element.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight),
        endInsetFor,
        beforeChange,
    } = {}) {
        const planFor = this.#planRows(width, style, endInsetFor);
        let changed = false;
        for (const row of rows) {
            const {line, text, margin = noMargin, decoration} = row;
            const plan = planFor(row, line, margin);
            const previous = this.#rendered.get(row);
            if (previous && previous.line === line && previous.plan === plan && previous.decoration === decoration &&
                previous.marginBytes === margin.bytes && previous.marginColumns === margin.columns) continue;
            if (!changed) beforeChange?.();
            this.#renderText(text, line, plan, margin);
            this.#decorate?.(text, line, decoration);
            this.#rendered.set(row, {line, plan, decoration, marginBytes: margin.bytes, marginColumns: margin.columns});
            changed = true;
        }
    }

    plan(row) {
        return this.#rendered.get(row)?.plan;
    }

    invalidate() {
        this.#rendered = new WeakMap();
    }

    // Retain one plan per mounted row and preserve its identity when the segments are equal.
    #planRows(width, style, endInsetFor) {
        if (!this.#enabled || !this.#context || width <= 0) return originalLine;
        const font = measurementFont(style);
        let measure;
        return (row, line, margin = noMargin) => {
            if (!line.reflow || line.left) return null;
            const endInset = line.right ? endInsetFor?.(row) : undefined;
            const previous = this.#plans.get(row);
            if (previous?.line === line && previous.font === font && previous.width === width &&
                previous.bytes === margin.bytes && previous.columns === margin.columns && previous.endInset === endInset) {
                return previous.plan;
            }

            measure ??= measureCode(this.#context, font, style.fontSize);
            const available = endInset === undefined ? width : width - endInset - measure('…');
            const segments = planReflow(line, available, measure, margin);
            let plan = segments.length > 1 ? segments : null;
            if (previous && samePlan(previous.plan, plan)) plan = previous.plan;
            this.#plans.set(row, {line, font, width, bytes: margin.bytes, columns: margin.columns, endInset, plan});
            return plan;
        };
    }

    dispose() {
        const {ownerDocument: document} = this.#element;
        this.#resize?.disconnect();
        this.#resize = null;
        if (this.#frame !== null) document.defaultView.cancelAnimationFrame(this.#frame);
        document.removeEventListener('selectionchange', this.#selectionChanged);
        document.removeEventListener('copy', this.#copy);
    }
}

// A window-backed evidence preview, shared by Dependencies and the service map.
export function createSourceExcerpt() {
    const code = document.createElement('pre');
    code.setAttribute('aria-label', 'Captured source excerpt');
    code.tabIndex = 0;
    let rows = [];
    const layout = new SourceLayout(code, {rows: () => rows, update: reflow, collapseWrapSpace: true});

    function reflow() {
        if (!rows.length || !code.clientWidth || layout.defer()) return;
        layout.render(rows, {style: getComputedStyle(rows[0].row), endInsetFor: () => 0});
    }

    return {
        code,
        dispose: () => layout.dispose(),
        setReflow(enabled) {
            layout.setReflow(enabled);
            reflow();
        },
        show(source, highlight) {
            code.style.setProperty('--evidence-line-digits', String(source.lines.at(-1)?.number ?? 1).length);
            rows = source.lines.map(line => {
                const row = document.createElement('span');
                row.className = 'evidence-line';
                row.classList.toggle('reference-line', line.number === highlight);
                const number = document.createElement('span');
                number.textContent = line.number;
                number.className = 'evidence-line-number';
                const text = document.createElement('span');
                row.append(number, text);
                return {row, text, line};
            });
            code.replaceChildren(...rows.map(({row}) => row));
            reflow();
        },
    };
}
