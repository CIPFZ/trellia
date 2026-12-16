"""Validate one process at a time, then compare independent runs."""
import ctypes as c
import math
import evidence as e


class Changed(ValueError):
    """The comparison conditions changed during the measurement."""


def transport():
    """CoreAudio default output transport FourCC only. Never log a device name or UID."""
    audio = c.CDLL('/System/Library/Frameworks/CoreAudio.framework/CoreAudio')

    def read(obj, selector):
        key = (c.c_uint32 * 3)(int.from_bytes(selector, 'big'), int.from_bytes(b'glob', 'big'), 0)
        size, value = c.c_uint32(4), c.c_uint32()
        code = audio.AudioObjectGetPropertyData(obj, key, 0, None, c.byref(size), c.byref(value))
        if code or size.value != 4 or not value.value:
            raise e.Blocked(f'default output {selector!r} unavailable ({code})')
        return value.value

    return read(read(1, b'dOut'), b'tran').to_bytes(4, 'big').decode('ascii')


def check_round(row, mode):
    window = row['window']
    e.require(row['pid'] > 0 and row['pid'] == window['pid'], 'window pid')
    e.require(row['mode'] == mode and row['exit'] == 0 and row['ready_ns'] > 0
              and row['submit_ns'] > 0, 'mode/exit/handshake')
    if window['focused'] is not True or window['minimized'] is not False:
        raise Changed(f"focused={window['focused']} minimized={window['minimized']}")
    geometry = window['geometry']
    e.require(window['side'] > 0 and len(geometry) == 3
              and all(math.isfinite(float(x)) and float(x) > 0 for x in geometry), 'geometry/side')
    count = row['counts']
    opens = int(mode not in ('A', 'animator'))
    e.require(count['open'] == count['opened'] == opens and count['failed'] == 0, 'open count')
    for key in ['audio_format', 'output_category']:
        value = row[key]
        e.require((isinstance(value, str) and value.strip()) if opens else value is None, key)
    e.require((row['opened_ns'] is not None) == bool(opens), 'opened_ns')


def compare(tag, item, references):
    if not tag.startswith(('start-', 'idle-')):
        return
    window = item['window']
    groups = {'window': {k: window[k] for k in ('geometry','side','focused','minimized')}}
    if tag.endswith(('-B','-C')):
        groups['output'] = {k: item[k] for k in ('output_category','audio_format')}
    for name, fields in groups.items():
        first, reference = references.setdefault(name, (tag, fields))
        for key, value in fields.items():
            if value != reference[key]:
                raise Changed(f'{key}={value!r} differs from {first} {reference[key]!r}')


def deltas(rounds):
    result = {}
    for a, b in ['AB', 'BC']:
        metrics = {}
        for key in ['cpu_pct', 'irq_s', 'pkg_s']:
            pairs = [rounds[f'idle-{i}-{b}']['metrics'][key] -
                     rounds[f'idle-{i}-{a}']['metrics'][key] for i in range(3)]
            metrics[key] = dict(e.span(pairs), pairs=pairs)
        result[b+'-'+a] = metrics
    return result
