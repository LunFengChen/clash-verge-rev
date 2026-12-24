import {
  AccountTreeOutlined,
  AddRounded,
  AutorenewRounded,
  BlockRounded,
  CheckCircleRounded,
  ComputerRounded,
  ContentCopyRounded,
  DeleteOutlineRounded,
  EditOutlined,
  ExpandLessRounded,
  ExpandMoreRounded,
  PeopleOutlineRounded,
  PlayArrowRounded,
  PushPinOutlined,
  RadarRounded,
  RefreshRounded,
  RestoreRounded,
  SaveRounded,
  SearchRounded,
  SettingsInputAntennaRounded,
  StopRounded,
  TuneRounded,
  UsbRounded,
  VisibilityOffOutlined,
  VisibilityOutlined,
  WarningAmberRounded,
  WifiOutlined,
  WifiTetheringRounded,
} from '@mui/icons-material'
import {
  Alert,
  Autocomplete,
  Box,
  Button,
  Card,
  CardContent,
  Chip,
  Collapse,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Divider,
  FormControl,
  FormControlLabel,
  Grid,
  IconButton,
  InputAdornment,
  InputLabel,
  MenuItem,
  Select,
  Slider,
  Stack,
  Switch,
  Tab,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableRow,
  Tabs,
  TextField,
  ToggleButton,
  ToggleButtonGroup,
  Tooltip,
  Typography,
  alpha,
} from '@mui/material'
import { useLockFn } from 'ahooks'
import { memo, useCallback, useEffect, useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { BasePage } from '@/components/base'
import { useProxiesData } from '@/providers/app-data-context'
import type {
  ApConfig_Serialize,
  ApEnvironmentMode,
  ApSlotConfig,
  ApStateSnapshot_Serialize,
  ConnectedStation_Serialize,
  ScannedWifiFingerprint,
  WirelessNicInfo,
} from '@/services/bindings'
import {
  apCloneScannedFingerprint,
  apGetState,
  apRotateIdentity,
  apSaveConfig,
  apScanNearby,
  apSetEnvMode,
  apStart,
  apStop,
  apUpdateSimulatedWifis,
} from '@/services/cmds'
import { showNotice } from '@/services/notice-service'

const COUNTRIES = ['CN', 'US', 'JP', 'HK', 'SG', 'GB']
const CHANNELS_5G = [36, 40, 44, 48, 149, 153, 157, 161]
const CHANNELS_2G = [1, 6, 11]
const FOLLOW_RULES_VALUE = 'FOLLOW_RULES'

type TabKey = 'hotspot' | 'environment'

interface ProxyOption {
  value: string
  label: string
  sublabel?: string
  section: string
}

const mono = { fontFamily: 'monospace', whiteSpace: 'nowrap' } as const

const tableSx = {
  '& th': {
    bgcolor: 'transparent',
    color: 'text.secondary',
    fontSize: '0.75rem',
    fontWeight: 600,
    whiteSpace: 'nowrap',
    py: 0.75,
    borderBottom: 1,
    borderColor: 'divider',
  },
  '& td': {
    py: 0.85,
  },
  '& tbody tr:last-child td': {
    borderBottom: 0,
  },
} as const

const channelFrequency = (channel: number) =>
  channel >= 36 ? 5000 + channel * 5 : 2407 + channel * 5

const formatBytes = (bytes: number) => {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B'
  const units = ['B', 'KiB', 'MiB', 'GiB', 'TiB']
  const exponent = Math.min(
    Math.floor(Math.log(bytes) / Math.log(1024)),
    units.length - 1,
  )
  const value = bytes / 1024 ** exponent
  return `${value.toFixed(exponent === 0 ? 0 : 1)} ${units[exponent]}`
}

const formatUptime = (startedAt: string | null, now: number) => {
  if (!startedAt) return '—'
  const started = Date.parse(startedAt)
  if (Number.isNaN(started)) return '—'
  const total = Math.max(0, Math.floor((now - started) / 1000))
  const hours = Math.floor(total / 3600)
  const minutes = Math.floor((total % 3600) / 60)
  const seconds = total % 60
  return [hours, minutes, seconds]
    .map((value) => String(value).padStart(2, '0'))
    .join(':')
}

const signalLevel = (dbm: number | null | undefined) => {
  if (dbm == null) return 0
  if (dbm >= -50) return 4
  if (dbm >= -60) return 3
  if (dbm >= -70) return 2
  if (dbm >= -80) return 1
  return 0
}

const SignalCell = ({ dbm }: { dbm: number | null | undefined }) => {
  const level = signalLevel(dbm)
  const color =
    level >= 3 ? 'success.main' : level === 2 ? 'warning.main' : 'error.main'
  return (
    <Stack direction="row" spacing={0.75} sx={{ alignItems: 'center' }}>
      <Stack
        direction="row"
        spacing={0.25}
        sx={{ alignItems: 'flex-end', height: 14 }}
      >
        {[1, 2, 3, 4].map((bar) => (
          <Box
            key={bar}
            sx={{
              width: 3,
              height: 3 + bar * 2.5,
              borderRadius: 0.5,
              bgcolor: bar <= level ? color : 'action.disabledBackground',
            }}
          />
        ))}
      </Stack>
      <Typography variant="caption" sx={mono}>
        {dbm == null ? '—' : `${dbm}`}
      </Typography>
    </Stack>
  )
}

const UptimeText = memo(
  ({
    startedAt,
    running,
    runningLabel,
    stoppedLabel,
  }: {
    startedAt: string | null
    running: boolean
    runningLabel: string
    stoppedLabel: string
  }) => {
    const [now, setNow] = useState(() => Date.now())
    useEffect(() => {
      if (!running) return
      const timer = window.setInterval(() => setNow(Date.now()), 1000)
      return () => window.clearInterval(timer)
    }, [running])

    return (
      <Typography variant="caption" sx={{ fontWeight: 600 }}>
        {running
          ? `${runningLabel} · ${formatUptime(startedAt, now)}`
          : stoppedLabel}
      </Typography>
    )
  },
)

const ProxyTargetPicker = memo(
  ({
    label,
    value,
    options,
    onChange,
  }: {
    label: string
    value: string
    options: ProxyOption[]
    onChange: (next: string) => void
  }) => {
    const normalized = value?.trim() ? value.trim() : FOLLOW_RULES_VALUE
    const allOptions = useMemo(() => {
      if (options.some((opt) => opt.value === normalized)) return options
      return [{ value: normalized, label: normalized, section: '' }, ...options]
    }, [options, normalized])

    const selected = useMemo(
      () => allOptions.find((opt) => opt.value === normalized) ?? allOptions[0],
      [allOptions, normalized],
    )

    const [query, setQuery] = useState('')
    const [open, setOpen] = useState(false)

    return (
      <Autocomplete
        size="small"
        fullWidth
        disableClearable
        autoSelect={false}
        autoHighlight={false}
        selectOnFocus={false}
        blurOnSelect
        open={open}
        onOpen={() => {
          setQuery('')
          setOpen(true)
        }}
        onClose={() => {
          setOpen(false)
          setQuery('')
        }}
        options={allOptions}
        value={selected}
        inputValue={open ? query : (selected?.label ?? normalized)}
        onInputChange={(_, newInput, reason) => {
          if (reason === 'input' || reason === 'clear') {
            setQuery(newInput)
          }
        }}
        groupBy={(opt) => opt.section}
        getOptionLabel={(opt) => opt.label}
        isOptionEqualToValue={(opt, val) => opt.value === val.value}
        onChange={(_, next, reason) => {
          if (reason === 'selectOption' && next) {
            onChange(next.value)
            setOpen(false)
            setQuery('')
          }
        }}
        renderOption={(props, opt) => {
          const { key, ...rest } = props
          return (
            <Box component="li" key={key} {...rest}>
              <Stack sx={{ minWidth: 0 }}>
                <Typography variant="body2" noWrap>
                  {opt.label}
                </Typography>
                {opt.sublabel && (
                  <Typography variant="caption" color="text.secondary" noWrap>
                    {opt.sublabel}
                  </Typography>
                )}
              </Stack>
            </Box>
          )
        }}
        renderInput={(params) => (
          <TextField
            {...params}
            label={label}
            slotProps={{
              ...params.slotProps,
              input: {
                ...params.slotProps.input,
                startAdornment: (
                  <>
                    <InputAdornment position="start">
                      <AccountTreeOutlined fontSize="small" color="primary" />
                    </InputAdornment>
                    {params.slotProps.input.startAdornment}
                  </>
                ),
              },
            }}
          />
        )}
      />
    )
  },
)

const Panel = ({
  title,
  icon,
  action,
  children,
}: {
  title: string
  icon?: React.ReactNode
  action?: React.ReactNode
  children: React.ReactNode
}) => (
  <Card variant="outlined" sx={{ borderRadius: 2 }}>
    <CardContent sx={{ p: 2, '&:last-child': { pb: 2 } }}>
      <Stack
        direction="row"
        sx={{
          justifyContent: 'space-between',
          alignItems: 'center',
          gap: 1,
          mb: 1.5,
        }}
      >
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          {icon}
          <Typography variant="subtitle2" sx={{ fontWeight: 600 }}>
            {title}
          </Typography>
        </Stack>
        {action}
      </Stack>
      {children}
    </CardContent>
  </Card>
)

const getSlots = (cfg: ApConfig_Serialize): ApSlotConfig[] =>
  cfg.slots && cfg.slots.length > 0
    ? cfg.slots
    : [cfg.dynamicSlot, cfg.hiddenSlot]

const withSlots = (
  cfg: ApConfig_Serialize,
  nextSlots: ApSlotConfig[],
): ApConfig_Serialize => ({
  ...cfg,
  slots: nextSlots,
  dynamicSlot: nextSlots[0] ?? cfg.dynamicSlot,
  hiddenSlot: nextSlots[1] ?? cfg.hiddenSlot,
})

const slotInterfaceLabel = (
  apInterface: string,
  slots: ApSlotConfig[],
  slotId: string,
): string => {
  const enabledIdx = slots
    .filter((s) => s.enabled)
    .findIndex((s) => s.id === slotId)
  if (enabledIdx < 0) return '—'
  return enabledIdx === 0 ? apInterface || 'ap0' : `cvap${enabledIdx - 1}`
}

const ApPage = () => {
  const { t } = useTranslation()
  const { proxyView } = useProxiesData(true)

  const [tab, setTab] = useState<TabKey>('hotspot')
  const [snapshot, setSnapshot] = useState<ApStateSnapshot_Serialize | null>(
    null,
  )
  const [draft, setDraft] = useState<ApConfig_Serialize | null>(null)
  const [loading, setLoading] = useState(false)
  const [scanning, setScanning] = useState(false)

  const [visiblePwdIds, setVisiblePwdIds] = useState<Record<string, boolean>>(
    {},
  )
  const [showAdvancedSection, setShowAdvancedSection] = useState(false)

  const [wifiQuery, setWifiQuery] = useState('')
  const [cloneTargetSlotId, setCloneTargetSlotId] = useState('')
  const [selectedWifi, setSelectedWifi] =
    useState<ScannedWifiFingerprint | null>(null)
  const [renamingStation, setRenamingStation] =
    useState<ConnectedStation_Serialize | null>(null)
  const [renameInput, setRenameInput] = useState('')
  const [upstreamsText, setUpstreamsText] = useState('')
  const [newLease, setNewLease] = useState({ mac: '', ip: '', hostname: '' })
  const [newHost, setNewHost] = useState({ domain: '', ip: '' })
  const [newBlockedMac, setNewBlockedMac] = useState('')

  const syncSnapshot = useCallback((next: ApStateSnapshot_Serialize) => {
    setSnapshot(next)
    setDraft(next.config)
    setUpstreamsText(next.config.dns.upstreams.join(', '))
    const slots = getSlots(next.config)
    setCloneTargetSlotId((prev) =>
      slots.some((s) => s.id === prev) ? prev : (slots[0]?.id ?? ''),
    )
  }, [])

  const proxyOptions = useMemo<ProxyOption[]>(() => {
    const systemSection = t('ap.wireless.proxy.systemSection')
    const groupSection = t('ap.wireless.proxy.groupSection')
    const nodeSection = t('ap.wireless.proxy.nodeSection')

    const opts: ProxyOption[] = [
      {
        value: FOLLOW_RULES_VALUE,
        label: t('ap.wireless.proxy.followRules'),
        section: systemSection,
      },
      {
        value: 'DIRECT',
        label: t('ap.wireless.proxy.direct'),
        section: systemSection,
      },
      {
        value: 'REJECT',
        label: t('ap.wireless.proxy.reject'),
        section: systemSection,
      },
    ]

    const seen = new Set(opts.map((o) => o.value))
    if (proxyView) {
      for (const group of proxyView.groups) {
        if (!group.name || seen.has(group.name)) continue
        seen.add(group.name)
        opts.push({
          value: group.name,
          label: group.name,
          sublabel: group.now ? `${group.type} → ${group.now}` : group.type,
          section: groupSection,
        })
      }

      const nodes = Object.values(proxyView.records)
        .filter((rec) => rec.name && !seen.has(rec.name))
        .sort((a, b) => {
          const aChain =
            a.name.includes('[Chain]') || a.name.includes('链') ? 0 : 1
          const bChain =
            b.name.includes('[Chain]') || b.name.includes('链') ? 0 : 1
          if (aChain !== bChain) return aChain - bChain
          return a.name.localeCompare(b.name)
        })

      for (const node of nodes) {
        if (seen.has(node.name)) continue
        seen.add(node.name)
        opts.push({
          value: node.name,
          label: node.name,
          sublabel: node.type,
          section: nodeSection,
        })
      }
    }

    return opts
  }, [proxyView, t])

  const isDirty = useMemo(() => {
    if (!snapshot || !draft) return false
    return JSON.stringify(draft) !== JSON.stringify(snapshot.config)
  }, [snapshot, draft])

  useEffect(() => {
    let cancelled = false
    const load = async () => {
      setLoading(true)
      try {
        const next = await apGetState()
        if (!cancelled) syncSnapshot(next)
      } catch (err) {
        if (!cancelled) showNotice.error(err)
      } finally {
        if (!cancelled) setLoading(false)
      }
    }
    void load()
    return () => {
      cancelled = true
    }
  }, [syncSnapshot])

  const isRunning = snapshot?.status.running ?? false

  useEffect(() => {
    if (tab !== 'hotspot') return
    let cancelled = false
    let busy = false
    const timer = window.setInterval(async () => {
      if (
        busy ||
        document.visibilityState !== 'visible' ||
        document.activeElement?.tagName === 'INPUT'
      ) {
        return
      }
      busy = true
      try {
        const next = await apGetState()
        if (!cancelled) setSnapshot(next)
      } catch {
        // Ignore transient polling errors
      } finally {
        busy = false
      }
    }, 5000)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [tab])

  const persistDraft = useLockFn(
    async (nextDraft: ApConfig_Serialize, silent = false) => {
      setLoading(true)
      try {
        const next = await apSaveConfig(nextDraft)
        syncSnapshot(next)
        if (!silent) showNotice.success(t('ap.notices.saved'))
      } catch (err) {
        showNotice.error(err)
      } finally {
        setLoading(false)
      }
    },
  )

  const loadState = useLockFn(async () => {
    setLoading(true)
    try {
      const next = await apGetState()
      syncSnapshot(next)
    } catch (err) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  })

  const handleAssignNicRole = (nic: WirelessNicInfo, role: 'ap' | 'uplink') => {
    if (!draft) return
    const updated: ApConfig_Serialize =
      role === 'ap'
        ? { ...draft, apInterface: nic.name, apDeviceKey: nic.deviceKey }
        : {
            ...draft,
            uplinkInterface: nic.name,
            uplinkDeviceKey: nic.deviceKey,
            scanInterface: nic.name,
          }
    setDraft(updated)
    void persistDraft(updated)
  }

  const updateSlot = (slotId: string, patch: Partial<ApSlotConfig>) => {
    if (!draft) return
    const nextSlots = getSlots(draft).map((slot) =>
      slot.id === slotId ? { ...slot, ...patch } : slot,
    )
    setDraft(withSlots(draft, nextSlots))
  }

  const handleAddSlot = () => {
    if (!draft) return
    const current = getSlots(draft)
    const nextNum = current.length + 1
    const usedThirdOctets = new Set(
      current.map((s) => Number(s.subnet.split('.')[2] ?? 0)),
    )
    let third = 240 + nextNum
    while (usedThirdOctets.has(third) && third < 254) {
      third += 1
    }
    const newSlot: ApSlotConfig = {
      id: `slot-${Date.now().toString(36)}`,
      label: `BSS #${nextNum}`,
      ssid: `WiFi_${nextNum}_${Math.random().toString(16).slice(2, 6).toUpperCase()}`,
      password: current[0]?.password || 'xiaofeng77717',
      bssid: '',
      subnet: `192.168.${third}.1/24`,
      hidden: false,
      fixed: false,
      enabled: true,
      brandId: current[0]?.brandId || 'xiaomi',
      proxyGroup: FOLLOW_RULES_VALUE,
    }
    setDraft(withSlots(draft, [...current, newSlot]))
  }

  const handleDeleteSlot = (slotId: string) => {
    if (!draft) return
    const current = getSlots(draft)
    if (current.length <= 1) return
    const nextSlots = current.filter((s) => s.id !== slotId)
    setDraft(withSlots(draft, nextSlots))
  }

  const handlePinStationIp = (station: ConnectedStation_Serialize) => {
    if (!draft || !station.mac || !station.ip) return
    const updated: ApConfig_Serialize = {
      ...draft,
      staticLeases: [
        ...draft.staticLeases.filter(
          (l) => l.mac.toLowerCase() !== station.mac.toLowerCase(),
        ),
        {
          mac: station.mac,
          ip: station.ip,
          hostname: station.hostname || '',
        },
      ],
    }
    setDraft(updated)
    void persistDraft(updated)
  }

  const handleSaveStationRename = () => {
    if (!draft || !renamingStation || !renamingStation.ip) return
    const cleanName = renameInput
      .trim()
      .replace(/\s+/g, '-')
      .replace(/[^a-zA-Z0-9._-]/g, '')
    const updated: ApConfig_Serialize = {
      ...draft,
      staticLeases: [
        ...draft.staticLeases.filter(
          (l) => l.mac.toLowerCase() !== renamingStation.mac.toLowerCase(),
        ),
        {
          mac: renamingStation.mac,
          ip: renamingStation.ip,
          hostname: cleanName,
        },
      ],
    }
    setRenamingStation(null)
    setRenameInput('')
    setDraft(updated)
    void persistDraft(updated)
  }

  const handleToggleBlockStation = (mac: string) => {
    if (!draft || !mac) return
    const lower = mac.toLowerCase()
    const isBlocked = draft.access.blockedMacs.some(
      (m) => m.toLowerCase() === lower,
    )
    const updated: ApConfig_Serialize = {
      ...draft,
      access: {
        ...draft.access,
        blockedMacs: isBlocked
          ? draft.access.blockedMacs.filter((m) => m.toLowerCase() !== lower)
          : [...draft.access.blockedMacs, mac],
      },
    }
    setDraft(updated)
    void persistDraft(updated)
  }

  const handleRotateSlot = useLockFn(async (slotId: string) => {
    setLoading(true)
    try {
      const next = await apRotateIdentity(null, null, slotId)
      syncSnapshot(next)
      const rotated =
        getSlots(next.config).find((s) => s.id === slotId) ??
        next.config.dynamicSlot
      showNotice.success(
        t('ap.notices.rotated', {
          ssid: rotated.ssid,
          bssid: rotated.bssid,
        }),
      )
    } catch (err) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  })

  const handleStartStop = useLockFn(async () => {
    if (!snapshot) return
    setLoading(true)
    try {
      if (snapshot.status.running) {
        const next = await apStop()
        syncSnapshot(next)
        showNotice.success(t('ap.notices.stopped'))
      } else {
        if (draft && isDirty) {
          await apSaveConfig(draft)
        }
        const next = await apStart()
        syncSnapshot(next)
        showNotice.success(t('ap.notices.started'))
      }
    } catch (err) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  })

  const handleScan = useLockFn(async () => {
    setScanning(true)
    try {
      const next = await apScanNearby()
      syncSnapshot(next)
      showNotice.success(
        t('ap.notices.scanned', { count: next.scannedWifis.length }),
      )
    } catch (err) {
      showNotice.error(err)
    } finally {
      setScanning(false)
    }
  })

  const handleEnvModeChange = useLockFn(
    async (_: unknown, mode: ApEnvironmentMode | null) => {
      if (!mode || !draft || mode === draft.envMode) return
      setLoading(true)
      try {
        const next = await apSetEnvMode(mode, false)
        syncSnapshot(next)
      } catch (err) {
        showNotice.error(err)
      } finally {
        setLoading(false)
      }
    },
  )

  const handleRegenerateSimulated = useLockFn(async () => {
    setLoading(true)
    try {
      const next = await apSetEnvMode('simulated', true)
      syncSnapshot(next)
      showNotice.success(t('ap.notices.regenerated'))
    } catch (err) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  })

  const handleCloneWifi = useLockFn(async (bssid: string) => {
    setLoading(true)
    try {
      const next = await apCloneScannedFingerprint(
        bssid,
        cloneTargetSlotId || null,
      )
      syncSnapshot(next)
      setSelectedWifi(null)
      setTab('hotspot')
      showNotice.success(t('ap.notices.cloned'))
    } catch (err) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  })

  const handleToggleSimulatedEntry = useLockFn(async (id: string) => {
    if (!draft) return
    const updated = draft.simulatedWifis.map((item) =>
      item.id === id ? { ...item, enabled: !item.enabled } : item,
    )
    try {
      const next = await apUpdateSimulatedWifis(updated)
      syncSnapshot(next)
    } catch (err) {
      showNotice.error(err)
    }
  })

  const copyText = (text: string) => {
    if (!text) return
    void navigator.clipboard.writeText(text)
    showNotice.success(t('shared.feedback.notifications.common.copySuccess'))
  }

  const updateCapture = (patch: Partial<ApConfig_Serialize['capture']>) => {
    if (!draft) return
    setDraft({ ...draft, capture: { ...draft.capture, ...patch } })
  }

  const updateDns = (patch: Partial<ApConfig_Serialize['dns']>) => {
    if (!draft) return
    setDraft({ ...draft, dns: { ...draft.dns, ...patch } })
  }

  const updateAccess = (patch: Partial<ApConfig_Serialize['access']>) => {
    if (!draft) return
    setDraft({ ...draft, access: { ...draft.access, ...patch } })
  }

  const addHostOverride = () => {
    const domain = newHost.domain.trim()
    const ip = newHost.ip.trim()
    if (!draft || !domain || !ip) return
    updateDns({
      hosts: [
        ...draft.dns.hosts.filter((h) => h.domain !== domain),
        { domain, ip },
      ],
    })
    setNewHost({ domain: '', ip: '' })
  }

  const addStaticLease = () => {
    const mac = newLease.mac.trim()
    const ip = newLease.ip.trim()
    const hostname = newLease.hostname.trim()
    if (!draft || !mac || !ip) return
    setDraft({
      ...draft,
      staticLeases: [
        ...draft.staticLeases.filter(
          (l) => l.mac.toLowerCase() !== mac.toLowerCase(),
        ),
        { mac, ip, hostname },
      ],
    })
    setNewLease({ mac: '', ip: '', hostname: '' })
  }

  const addBlockedMac = () => {
    const mac = newBlockedMac.trim()
    if (!draft || !mac) return
    if (
      !draft.access.blockedMacs.some(
        (item) => item.toLowerCase() === mac.toLowerCase(),
      )
    ) {
      updateAccess({ blockedMacs: [...draft.access.blockedMacs, mac] })
    }
    setNewBlockedMac('')
  }

  const hardening = snapshot?.status.hardening
  const status = snapshot?.status
  const nics = snapshot?.nics ?? []
  const activeApNic = nics.find((n) => n.name === draft?.apInterface)
  const maxApBss = activeApNic?.maxApBss || 8
  const apIsBuiltinUplink = Boolean(
    activeApNic && activeApNic.isBuiltin && activeApNic.isUplink,
  )
  const slots = draft ? getSlots(draft) : []
  const enabledSlotCount = slots.filter((s) => s.enabled).length
  const channels = draft?.band === '2.4GHz' ? CHANNELS_2G : CHANNELS_5G
  const stations: ConnectedStation_Serialize[] = status?.connectedStations ?? []
  const channel = draft?.channel ?? 0

  const filteredScannedWifis = useMemo(() => {
    const list = snapshot?.scannedWifis ?? []
    const q = wifiQuery.trim().toLowerCase()
    if (!q) return list
    return list.filter(
      (w) =>
        w.ssid.toLowerCase().includes(q) ||
        w.bssid.toLowerCase().includes(q) ||
        w.vendor.toLowerCase().includes(q),
    )
  }, [snapshot?.scannedWifis, wifiQuery])

  const ssidLabel = (wifi: ScannedWifiFingerprint) => {
    if (wifi.ssid) return wifi.ssid
    const match = slots.find(
      (s) => s.bssid.toLowerCase() === wifi.bssid.toLowerCase(),
    )
    return match ? match.ssid : t('ap.environment.unknownSsid')
  }

  const header = (
    <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
      <Stack
        direction="row"
        spacing={0.75}
        sx={{
          alignItems: 'center',
          px: 1.25,
          py: 0.4,
          borderRadius: 99,
          border: 1,
          borderColor: isRunning ? 'success.main' : 'divider',
          bgcolor: (theme) =>
            isRunning ? alpha(theme.palette.success.main, 0.08) : 'transparent',
        }}
      >
        <Box
          sx={(theme) => ({
            width: 8,
            height: 8,
            borderRadius: '50%',
            bgcolor: isRunning
              ? theme.palette.success.main
              : theme.palette.text.disabled,
          })}
        />
        <UptimeText
          startedAt={status?.startedAt ?? null}
          running={isRunning}
          runningLabel={t('ap.hardware.status.running')}
          stoppedLabel={t('ap.hardware.status.stopped')}
        />
      </Stack>

      {isDirty && (
        <>
          <Button
            size="small"
            variant="text"
            startIcon={<RestoreRounded />}
            disabled={loading}
            onClick={() => snapshot && syncSnapshot(snapshot)}
          >
            {t('ap.page.actions.discard')}
          </Button>
          <Button
            size="small"
            variant="contained"
            color="warning"
            startIcon={<SaveRounded />}
            disabled={loading || !draft}
            onClick={() => draft && void persistDraft(draft)}
          >
            {t('ap.page.actions.save')}
          </Button>
        </>
      )}

      <Tooltip title={t('ap.page.actions.refresh')}>
        <span>
          <IconButton
            size="small"
            disabled={loading}
            onClick={() => void loadState()}
          >
            <RefreshRounded fontSize="small" />
          </IconButton>
        </span>
      </Tooltip>

      <Button
        size="small"
        variant="contained"
        color={isRunning ? 'error' : 'primary'}
        startIcon={isRunning ? <StopRounded /> : <PlayArrowRounded />}
        disabled={loading || !draft}
        onClick={() => void handleStartStop()}
      >
        {isRunning ? t('ap.page.actions.stop') : t('ap.page.actions.start')}
      </Button>
    </Stack>
  )

  return (
    <BasePage title={t('ap.page.title')} header={header}>
      <Stack spacing={1.5} sx={{ pb: 2 }}>
        {status?.lastError && (
          <Alert severity="error" sx={{ py: 0.5 }}>
            {status.lastError}
          </Alert>
        )}

        {hardening?.apAdapterMissing && (
          <Alert severity="warning" sx={{ py: 0.5 }}>
            {t('ap.wireless.adapterMissing', {
              iface: draft?.apInterface || '—',
            })}
          </Alert>
        )}

        {apIsBuiltinUplink && (
          <Alert severity="warning" sx={{ py: 0.5 }}>
            {t('ap.wireless.uplinkApWarning', {
              iface: draft?.apInterface || '—',
            })}
          </Alert>
        )}

        <Tabs
          value={tab}
          onChange={(_, value: TabKey) => setTab(value)}
          sx={{
            minHeight: 38,
            borderBottom: 1,
            borderColor: 'divider',
            '& .MuiTab-root': { minHeight: 38, py: 0.75 },
          }}
        >
          <Tab value="hotspot" label={t('ap.tabs.overview')} />
          <Tab value="environment" label={t('ap.tabs.environment')} />
        </Tabs>

        {tab === 'hotspot' && draft && (
          <Grid container spacing={1.5}>
            {/* Left column: NICs + Equal Multi-BSS Wi-Fi Cards + Shared RF/Advanced */}
            <Grid size={{ xs: 12, lg: 7 }}>
              <Stack spacing={1.5}>
                <Panel
                  icon={
                    <SettingsInputAntennaRounded
                      color="primary"
                      fontSize="small"
                    />
                  }
                  title={t('ap.overview.nics')}
                >
                  <Table size="small" sx={tableSx}>
                    <TableHead>
                      <TableRow>
                        <TableCell>
                          {t('ap.overview.columns.interface')}
                        </TableCell>
                        <TableCell>{t('ap.overview.columns.type')}</TableCell>
                        <TableCell>
                          {t('ap.overview.columns.driverPhy')}
                        </TableCell>
                        <TableCell>{t('ap.overview.columns.ipSsid')}</TableCell>
                        <TableCell align="right">
                          {t('ap.overview.columns.actions')}
                        </TableCell>
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {nics.map((nic) => {
                        const isAp = draft.apInterface === nic.name
                        const isUplinkCfg = draft.uplinkInterface === nic.name
                        return (
                          <TableRow key={nic.name} hover>
                            <TableCell>
                              <Stack
                                direction="row"
                                spacing={0.75}
                                sx={{ alignItems: 'center' }}
                              >
                                <Typography
                                  variant="body2"
                                  sx={{ ...mono, fontWeight: 600 }}
                                >
                                  {nic.name}
                                </Typography>
                                {isAp && (
                                  <Chip
                                    size="small"
                                    color="primary"
                                    label="AP"
                                    sx={{ height: 18, fontSize: '0.7rem' }}
                                  />
                                )}
                                {isUplinkCfg && (
                                  <Chip
                                    size="small"
                                    color="success"
                                    variant="outlined"
                                    label={t('ap.status.uplink')}
                                    sx={{ height: 18, fontSize: '0.7rem' }}
                                  />
                                )}
                              </Stack>
                            </TableCell>
                            <TableCell>
                              <Stack
                                direction="row"
                                spacing={0.5}
                                sx={{ alignItems: 'center' }}
                              >
                                <Chip
                                  size="small"
                                  icon={
                                    nic.isBuiltin ? (
                                      <ComputerRounded fontSize="small" />
                                    ) : (
                                      <UsbRounded fontSize="small" />
                                    )
                                  }
                                  color={nic.isBuiltin ? 'warning' : 'info'}
                                  variant="outlined"
                                  label={
                                    nic.isBuiltin
                                      ? `${t('ap.overview.nicBuiltin')} (${nic.busType})`
                                      : `${t('ap.overview.nicUsb')} (${nic.busType})`
                                  }
                                />
                                {nic.isSupportedAp && nic.maxApBss > 0 && (
                                  <Chip
                                    size="small"
                                    variant="outlined"
                                    label={`${nic.maxApBss} BSS`}
                                    sx={{ height: 20, fontSize: '0.7rem' }}
                                  />
                                )}
                              </Stack>
                            </TableCell>
                            <TableCell>
                              <Typography variant="caption" sx={mono}>
                                {nic.driver || '—'} · {nic.phy || '—'}
                              </Typography>
                            </TableCell>
                            <TableCell>
                              <Typography variant="caption" sx={mono}>
                                {nic.ipv4 || '—'}
                                {nic.connectedSsid
                                  ? ` · ${nic.connectedSsid}`
                                  : ''}
                              </Typography>
                            </TableCell>
                            <TableCell align="right">
                              <Stack
                                direction="row"
                                spacing={0.5}
                                sx={{ justifyContent: 'flex-end' }}
                              >
                                <Button
                                  size="small"
                                  variant={isAp ? 'contained' : 'outlined'}
                                  disabled={
                                    loading || isAp || !nic.isSupportedAp
                                  }
                                  onClick={() => handleAssignNicRole(nic, 'ap')}
                                >
                                  {t('ap.overview.setAsAp')}
                                </Button>
                                <Button
                                  size="small"
                                  variant={isUplinkCfg ? 'contained' : 'text'}
                                  color="secondary"
                                  disabled={loading || isUplinkCfg}
                                  onClick={() =>
                                    handleAssignNicRole(nic, 'uplink')
                                  }
                                >
                                  {t('ap.overview.setAsUplink')}
                                </Button>
                              </Stack>
                            </TableCell>
                          </TableRow>
                        )
                      })}
                    </TableBody>
                  </Table>
                </Panel>

                {/* Equal Multi-BSS Panel: supports 1..N BSSIDs */}
                <Panel
                  icon={
                    <WifiTetheringRounded color="primary" fontSize="small" />
                  }
                  title={`${t('ap.overview.interfaces')} (${enabledSlotCount}/${slots.length} · max ${maxApBss} BSS)`}
                  action={
                    <Button
                      size="small"
                      variant="outlined"
                      startIcon={<AddRounded />}
                      disabled={
                        loading || slots.length >= Math.max(maxApBss, 2)
                      }
                      onClick={handleAddSlot}
                    >
                      + BSS
                    </Button>
                  }
                >
                  <Stack spacing={1.5}>
                    {/* Shared radio parameters for the physical adapter */}
                    <Grid
                      container
                      spacing={1.25}
                      sx={{ alignItems: 'center' }}
                    >
                      <Grid size={{ xs: 4, sm: 2.5 }}>
                        <FormControl fullWidth size="small">
                          <InputLabel>
                            {t('ap.wireless.fields.band')}
                          </InputLabel>
                          <Select
                            label={t('ap.wireless.fields.band')}
                            value={draft.band}
                            onChange={(e) => {
                              const band = e.target.value
                              setDraft({
                                ...draft,
                                band,
                                channel: band === '2.4GHz' ? 6 : 149,
                              })
                            }}
                          >
                            <MenuItem value="5GHz">5GHz</MenuItem>
                            <MenuItem value="2.4GHz">2.4GHz</MenuItem>
                          </Select>
                        </FormControl>
                      </Grid>
                      <Grid size={{ xs: 4, sm: 3.5 }}>
                        <FormControl fullWidth size="small">
                          <InputLabel>
                            {t('ap.wireless.fields.channel')}
                          </InputLabel>
                          <Select
                            label={t('ap.wireless.fields.channel')}
                            value={draft.channel}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                channel: Number(e.target.value),
                              })
                            }
                          >
                            {channels.map((value) => (
                              <MenuItem key={value} value={value}>
                                CH {value} · {channelFrequency(value)}M
                              </MenuItem>
                            ))}
                          </Select>
                        </FormControl>
                      </Grid>
                      <Grid size={{ xs: 4, sm: 2 }}>
                        <FormControl fullWidth size="small">
                          <InputLabel>
                            {t('ap.wireless.fields.country')}
                          </InputLabel>
                          <Select
                            label={t('ap.wireless.fields.country')}
                            value={draft.countryCode}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                countryCode: e.target.value,
                              })
                            }
                          >
                            {COUNTRIES.map((code) => (
                              <MenuItem key={code} value={code}>
                                {code}
                              </MenuItem>
                            ))}
                          </Select>
                        </FormControl>
                      </Grid>
                      <Grid size={{ xs: 12, sm: 4 }}>
                        <Box sx={{ px: 1 }}>
                          <Typography variant="caption" color="text.secondary">
                            {t('ap.status.txPower')}: {draft.txPowerDbm} dBm
                          </Typography>
                          <Slider
                            size="small"
                            min={3}
                            max={20}
                            value={draft.txPowerDbm}
                            onChange={(_, value) =>
                              setDraft({
                                ...draft,
                                txPowerDbm: Array.isArray(value)
                                  ? value[0]
                                  : value,
                              })
                            }
                          />
                        </Box>
                      </Grid>
                    </Grid>

                    {/* Equal peer BSS cards */}
                    {slots.map((slot, idx) => {
                      const ifaceName = slotInterfaceLabel(
                        draft.apInterface,
                        slots,
                        slot.id,
                      )
                      const pwdVisible = Boolean(visiblePwdIds[slot.id])
                      return (
                        <Box
                          key={slot.id}
                          sx={(theme) => ({
                            p: 1.5,
                            borderRadius: 2,
                            border: 1,
                            borderColor: slot.enabled
                              ? alpha(
                                  idx === 0
                                    ? theme.palette.primary.main
                                    : theme.palette.secondary.main,
                                  0.35,
                                )
                              : 'divider',
                            opacity: slot.enabled ? 1 : 0.65,
                          })}
                        >
                          <Stack
                            direction="row"
                            sx={{
                              justifyContent: 'space-between',
                              alignItems: 'center',
                              mb: 1.25,
                              gap: 1,
                            }}
                          >
                            <Stack
                              direction="row"
                              spacing={0.75}
                              sx={{ alignItems: 'center', flexWrap: 'wrap' }}
                            >
                              <Switch
                                size="small"
                                checked={slot.enabled}
                                disabled={idx === 0 && enabledSlotCount <= 1}
                                onChange={(e) =>
                                  updateSlot(slot.id, {
                                    enabled: e.target.checked,
                                  })
                                }
                              />
                              <Chip
                                size="small"
                                color={idx === 0 ? 'primary' : 'secondary'}
                                label={`BSS #${idx + 1} · ${ifaceName}`}
                                sx={{ height: 22 }}
                              />
                              {slot.hidden && (
                                <Chip
                                  size="small"
                                  variant="outlined"
                                  label={t('ap.environment.hidden')}
                                  sx={{ height: 20 }}
                                />
                              )}
                            </Stack>

                            <Stack
                              direction="row"
                              spacing={0.5}
                              sx={{ alignItems: 'center' }}
                            >
                              <Tooltip
                                title={t('ap.page.actions.newEnvironment')}
                              >
                                <span>
                                  <Button
                                    size="small"
                                    variant="text"
                                    startIcon={<AutorenewRounded />}
                                    disabled={loading}
                                    onClick={() =>
                                      void handleRotateSlot(slot.id)
                                    }
                                  >
                                    {t('ap.environment.regenerate')}
                                  </Button>
                                </span>
                              </Tooltip>
                              {idx > 0 && (
                                <IconButton
                                  size="small"
                                  color="error"
                                  disabled={loading}
                                  onClick={() => handleDeleteSlot(slot.id)}
                                >
                                  <DeleteOutlineRounded fontSize="small" />
                                </IconButton>
                              )}
                            </Stack>
                          </Stack>

                          <Grid container spacing={1.25}>
                            <Grid size={{ xs: 12, sm: 4 }}>
                              <TextField
                                fullWidth
                                size="small"
                                label={t('ap.wireless.fields.ssid')}
                                value={slot.ssid}
                                onChange={(e) =>
                                  updateSlot(slot.id, { ssid: e.target.value })
                                }
                              />
                            </Grid>
                            <Grid size={{ xs: 12, sm: 4 }}>
                              <TextField
                                fullWidth
                                size="small"
                                type={pwdVisible ? 'text' : 'password'}
                                label={t('ap.wireless.fields.password')}
                                value={slot.password}
                                onChange={(e) =>
                                  updateSlot(slot.id, {
                                    password: e.target.value,
                                  })
                                }
                                slotProps={{
                                  input: {
                                    endAdornment: (
                                      <InputAdornment position="end">
                                        <IconButton
                                          size="small"
                                          onClick={() =>
                                            setVisiblePwdIds((prev) => ({
                                              ...prev,
                                              [slot.id]: !prev[slot.id],
                                            }))
                                          }
                                        >
                                          {pwdVisible ? (
                                            <VisibilityOffOutlined fontSize="small" />
                                          ) : (
                                            <VisibilityOutlined fontSize="small" />
                                          )}
                                        </IconButton>
                                        <IconButton
                                          size="small"
                                          onClick={() =>
                                            copyText(slot.password)
                                          }
                                        >
                                          <ContentCopyRounded fontSize="small" />
                                        </IconButton>
                                      </InputAdornment>
                                    ),
                                  },
                                }}
                              />
                            </Grid>
                            <Grid size={{ xs: 12, sm: 4 }}>
                              <ProxyTargetPicker
                                label={t('ap.wireless.proxy.label')}
                                value={slot.proxyGroup}
                                options={proxyOptions}
                                onChange={(nextProxy) =>
                                  updateSlot(slot.id, { proxyGroup: nextProxy })
                                }
                              />
                            </Grid>

                            <Grid size={{ xs: 12, sm: 4 }}>
                              <TextField
                                fullWidth
                                size="small"
                                label="BSSID"
                                value={slot.bssid}
                                onChange={(e) =>
                                  updateSlot(slot.id, { bssid: e.target.value })
                                }
                                slotProps={{
                                  input: { sx: { fontFamily: 'monospace' } },
                                }}
                              />
                            </Grid>
                            <Grid size={{ xs: 6, sm: 3 }}>
                              <FormControl fullWidth size="small">
                                <InputLabel>
                                  {t('ap.wireless.fields.brand')}
                                </InputLabel>
                                <Select
                                  label={t('ap.wireless.fields.brand')}
                                  value={slot.brandId}
                                  onChange={(e) =>
                                    updateSlot(slot.id, {
                                      brandId: e.target.value,
                                    })
                                  }
                                >
                                  {(snapshot?.brands ?? []).map((brand) => (
                                    <MenuItem key={brand.id} value={brand.id}>
                                      {brand.name}
                                    </MenuItem>
                                  ))}
                                </Select>
                              </FormControl>
                            </Grid>
                            <Grid size={{ xs: 6, sm: 3 }}>
                              <TextField
                                fullWidth
                                size="small"
                                label={t('ap.wireless.fields.subnet')}
                                value={slot.subnet}
                                onChange={(e) =>
                                  updateSlot(slot.id, {
                                    subnet: e.target.value,
                                  })
                                }
                              />
                            </Grid>
                            <Grid
                              size={{ xs: 12, sm: 2 }}
                              sx={{ display: 'flex', alignItems: 'center' }}
                            >
                              <FormControlLabel
                                control={
                                  <Switch
                                    size="small"
                                    checked={slot.hidden}
                                    onChange={(e) =>
                                      updateSlot(slot.id, {
                                        hidden: e.target.checked,
                                      })
                                    }
                                  />
                                }
                                label={
                                  <Typography variant="caption">
                                    {t('ap.environment.hidden')}
                                  </Typography>
                                }
                              />
                            </Grid>
                          </Grid>
                        </Box>
                      )
                    })}

                    {/* Single clean drawer for global network/hardening switches */}
                    <Box>
                      <Button
                        size="small"
                        color="inherit"
                        startIcon={<TuneRounded fontSize="small" />}
                        endIcon={
                          showAdvancedSection ? (
                            <ExpandLessRounded />
                          ) : (
                            <ExpandMoreRounded />
                          )
                        }
                        onClick={() => setShowAdvancedSection((prev) => !prev)}
                      >
                        {t('ap.tabs.network')} (DNS · DHCP · ACL · QUIC)
                      </Button>

                      <Collapse in={showAdvancedSection}>
                        <Box
                          sx={{
                            mt: 1,
                            p: 1.5,
                            borderRadius: 1.5,
                            bgcolor: 'action.hover',
                          }}
                        >
                          <Stack spacing={1.5}>
                            <Stack
                              direction="row"
                              spacing={1.5}
                              sx={{ flexWrap: 'wrap' }}
                            >
                              <FormControlLabel
                                control={
                                  <Switch
                                    size="small"
                                    checked={draft.apIsolate}
                                    onChange={(e) =>
                                      setDraft({
                                        ...draft,
                                        apIsolate: e.target.checked,
                                      })
                                    }
                                  />
                                }
                                label={t('ap.wireless.switches.apIsolate')}
                              />
                              <FormControlLabel
                                control={
                                  <Switch
                                    size="small"
                                    checked={draft.blockIpv6}
                                    onChange={(e) =>
                                      setDraft({
                                        ...draft,
                                        blockIpv6: e.target.checked,
                                      })
                                    }
                                  />
                                }
                                label={t('ap.wireless.switches.blockIpv6')}
                              />
                              <FormControlLabel
                                control={
                                  <Switch
                                    size="small"
                                    checked={draft.alignMacBssid}
                                    onChange={(e) =>
                                      setDraft({
                                        ...draft,
                                        alignMacBssid: e.target.checked,
                                      })
                                    }
                                  />
                                }
                                label={t('ap.wireless.switches.alignMac')}
                              />
                            </Stack>

                            <Divider />

                            <TextField
                              fullWidth
                              size="small"
                              label={t('ap.network.dns.upstreams')}
                              placeholder="223.5.5.5, 1.1.1.1"
                              value={upstreamsText}
                              onChange={(event) => {
                                const text = event.target.value
                                setUpstreamsText(text)
                                updateDns({
                                  upstreams: text
                                    .split(/[\s,]+/)
                                    .map((value) => value.trim())
                                    .filter(Boolean),
                                })
                              }}
                            />

                            <Stack
                              direction="row"
                              spacing={1}
                              sx={{ flexWrap: 'wrap' }}
                            >
                              <TextField
                                size="small"
                                label={t('ap.network.dns.domain')}
                                value={newHost.domain}
                                onChange={(e) =>
                                  setNewHost({
                                    ...newHost,
                                    domain: e.target.value,
                                  })
                                }
                                sx={{ flex: '1 1 160px' }}
                              />
                              <TextField
                                size="small"
                                label={t('ap.network.dns.ip')}
                                value={newHost.ip}
                                onChange={(e) =>
                                  setNewHost({ ...newHost, ip: e.target.value })
                                }
                                sx={{ flex: '1 1 120px' }}
                              />
                              <Button
                                size="small"
                                startIcon={<AddRounded />}
                                disabled={
                                  !newHost.domain.trim() || !newHost.ip.trim()
                                }
                                onClick={addHostOverride}
                              >
                                {t('ap.network.add')}
                              </Button>
                            </Stack>
                            {draft.dns.hosts.length > 0 && (
                              <Stack
                                direction="row"
                                spacing={0.75}
                                sx={{ flexWrap: 'wrap' }}
                              >
                                {draft.dns.hosts.map((host, index) => (
                                  <Chip
                                    key={host.domain}
                                    size="small"
                                    label={`${host.domain} → ${host.ip}`}
                                    onDelete={() =>
                                      updateDns({
                                        hosts: draft.dns.hosts.filter(
                                          (_, i) => i !== index,
                                        ),
                                      })
                                    }
                                    sx={mono}
                                  />
                                ))}
                              </Stack>
                            )}

                            <Stack
                              direction="row"
                              spacing={1}
                              sx={{ flexWrap: 'wrap' }}
                            >
                              <TextField
                                size="small"
                                label={t('ap.network.dhcp.mac')}
                                value={newLease.mac}
                                onChange={(e) =>
                                  setNewLease({
                                    ...newLease,
                                    mac: e.target.value,
                                  })
                                }
                                sx={{ flex: '1 1 150px' }}
                              />
                              <TextField
                                size="small"
                                label={t('ap.network.dhcp.ip')}
                                value={newLease.ip}
                                onChange={(e) =>
                                  setNewLease({
                                    ...newLease,
                                    ip: e.target.value,
                                  })
                                }
                                sx={{ flex: '1 1 110px' }}
                              />
                              <TextField
                                size="small"
                                label={t('ap.network.dhcp.hostname')}
                                value={newLease.hostname}
                                onChange={(e) =>
                                  setNewLease({
                                    ...newLease,
                                    hostname: e.target.value,
                                  })
                                }
                                sx={{ flex: '1 1 110px' }}
                              />
                              <Button
                                size="small"
                                startIcon={<AddRounded />}
                                disabled={
                                  !newLease.mac.trim() || !newLease.ip.trim()
                                }
                                onClick={addStaticLease}
                              >
                                {t('ap.network.add')}
                              </Button>
                            </Stack>
                            {draft.staticLeases.length > 0 && (
                              <Stack
                                direction="row"
                                spacing={0.75}
                                sx={{ flexWrap: 'wrap' }}
                              >
                                {draft.staticLeases.map((lease, index) => (
                                  <Chip
                                    key={lease.mac}
                                    size="small"
                                    label={`${lease.mac} → ${lease.ip}${lease.hostname ? ` (${lease.hostname})` : ''}`}
                                    onDelete={() =>
                                      setDraft({
                                        ...draft,
                                        staticLeases: draft.staticLeases.filter(
                                          (_, i) => i !== index,
                                        ),
                                      })
                                    }
                                    sx={mono}
                                  />
                                ))}
                              </Stack>
                            )}

                            <Stack
                              direction="row"
                              spacing={1}
                              sx={{ alignItems: 'center' }}
                            >
                              <TextField
                                size="small"
                                label={t('ap.network.access.mac')}
                                value={newBlockedMac}
                                onChange={(e) =>
                                  setNewBlockedMac(e.target.value)
                                }
                                sx={{ flex: '1 1 180px' }}
                              />
                              <Button
                                size="small"
                                startIcon={<AddRounded />}
                                disabled={!newBlockedMac.trim()}
                                onClick={addBlockedMac}
                              >
                                {t('ap.network.add')}
                              </Button>
                            </Stack>
                            {draft.access.blockedMacs.length > 0 && (
                              <Stack
                                direction="row"
                                spacing={0.75}
                                sx={{ flexWrap: 'wrap' }}
                              >
                                {draft.access.blockedMacs.map((mac) => (
                                  <Chip
                                    key={mac}
                                    size="small"
                                    color="error"
                                    variant="outlined"
                                    label={mac}
                                    onDelete={() =>
                                      updateAccess({
                                        blockedMacs:
                                          draft.access.blockedMacs.filter(
                                            (item) => item !== mac,
                                          ),
                                      })
                                    }
                                    sx={mono}
                                  />
                                ))}
                              </Stack>
                            )}

                            <Stack
                              direction="row"
                              spacing={1.5}
                              sx={{ flexWrap: 'wrap' }}
                            >
                              <FormControlLabel
                                control={
                                  <Switch
                                    size="small"
                                    checked={draft.dns.logQueries}
                                    onChange={(e) =>
                                      updateDns({
                                        logQueries: e.target.checked,
                                      })
                                    }
                                  />
                                }
                                label={t('ap.network.dns.logQueries')}
                              />
                              <FormControlLabel
                                control={
                                  <Switch
                                    size="small"
                                    checked={draft.capture.enabled}
                                    onChange={(e) =>
                                      updateCapture({
                                        enabled: e.target.checked,
                                      })
                                    }
                                  />
                                }
                                label={t('ap.network.traffic.enabled')}
                              />
                              {draft.capture.enabled && (
                                <>
                                  <FormControlLabel
                                    control={
                                      <Switch
                                        size="small"
                                        checked={draft.capture.blockQuic}
                                        onChange={(e) =>
                                          updateCapture({
                                            blockQuic: e.target.checked,
                                          })
                                        }
                                      />
                                    }
                                    label={t('ap.network.traffic.blockQuic')}
                                  />
                                  <FormControlLabel
                                    control={
                                      <Switch
                                        size="small"
                                        checked={draft.capture.blockDot}
                                        onChange={(e) =>
                                          updateCapture({
                                            blockDot: e.target.checked,
                                          })
                                        }
                                      />
                                    }
                                    label={t('ap.network.traffic.blockDot')}
                                  />
                                  <FormControlLabel
                                    control={
                                      <Switch
                                        size="small"
                                        checked={draft.capture.blockDoh}
                                        onChange={(e) =>
                                          updateCapture({
                                            blockDoh: e.target.checked,
                                          })
                                        }
                                      />
                                    }
                                    label={t('ap.network.traffic.blockDoh')}
                                  />
                                  <FormControlLabel
                                    control={
                                      <Switch
                                        size="small"
                                        checked={draft.capture.transparent}
                                        onChange={(e) =>
                                          updateCapture({
                                            transparent: e.target.checked,
                                          })
                                        }
                                      />
                                    }
                                    label={t('ap.network.traffic.transparent')}
                                  />
                                  {draft.capture.transparent && (
                                    <TextField
                                      size="small"
                                      type="number"
                                      sx={{ width: 200 }}
                                      label={t(
                                        'ap.network.traffic.transparentPort',
                                      )}
                                      value={draft.capture.transparentPort}
                                      onChange={(e) =>
                                        updateCapture({
                                          transparentPort:
                                            Number(e.target.value) || 0,
                                        })
                                      }
                                    />
                                  )}
                                </>
                              )}
                            </Stack>
                          </Stack>
                        </Box>
                      </Collapse>
                    </Box>
                  </Stack>
                </Panel>
              </Stack>
            </Grid>

            {/* Right column: Connected clients with Vendor/Model/SSID + Hardening */}
            <Grid size={{ xs: 12, lg: 5 }}>
              <Stack spacing={1.5}>
                <Panel
                  icon={
                    <PeopleOutlineRounded color="primary" fontSize="small" />
                  }
                  title={t('ap.overview.stations')}
                  action={
                    <Chip
                      size="small"
                      color={stations.length > 0 ? 'success' : 'default'}
                      label={stations.length}
                      sx={{ height: 20 }}
                    />
                  }
                >
                  <Table size="small" sx={tableSx}>
                    <TableHead>
                      <TableRow>
                        <TableCell>{t('ap.overview.columns.signal')}</TableCell>
                        <TableCell>
                          {t('ap.overview.columns.hostname')}
                        </TableCell>
                        <TableCell>{t('ap.overview.columns.rx')}</TableCell>
                        <TableCell align="right">
                          {t('ap.overview.columns.actions')}
                        </TableCell>
                      </TableRow>
                    </TableHead>
                    <TableBody>
                      {stations.length === 0 ? (
                        <TableRow>
                          <TableCell colSpan={4} align="center">
                            <Typography
                              variant="body2"
                              color="text.secondary"
                              sx={{ py: 4 }}
                            >
                              {isRunning
                                ? t('ap.overview.emptyStations')
                                : t('ap.overview.stoppedStations')}
                            </Typography>
                          </TableCell>
                        </TableRow>
                      ) : (
                        stations.map((station) => {
                          const isBlocked = draft.access.blockedMacs.some(
                            (m) =>
                              m.toLowerCase() === station.mac.toLowerCase(),
                          )
                          const isPinned = draft.staticLeases.some(
                            (l) =>
                              l.mac.toLowerCase() === station.mac.toLowerCase(),
                          )
                          const deviceTitle =
                            station.hostname ||
                            station.mdnsName ||
                            (station.vendor &&
                            !station.vendor.startsWith('Randomized') &&
                            station.vendor !== 'Unknown Vendor'
                              ? station.vendor
                              : station.osHint || station.ip || station.mac)
                          const subtitleParts = [
                            station.osHint,
                            station.mdnsName && station.mdnsName !== deviceTitle
                              ? station.mdnsName
                              : '',
                            station.vendor &&
                            station.vendor !== deviceTitle &&
                            !station.vendor.startsWith('Randomized') &&
                            station.vendor !== 'Unknown Vendor'
                              ? station.vendor
                              : '',
                          ].filter(Boolean)
                          return (
                            <TableRow
                              key={`${station.interface}-${station.mac}`}
                              hover
                            >
                              <TableCell>
                                <SignalCell dbm={station.signalDbm} />
                              </TableCell>
                              <TableCell>
                                <Stack
                                  direction="row"
                                  spacing={0.5}
                                  sx={{
                                    alignItems: 'center',
                                    flexWrap: 'wrap',
                                  }}
                                >
                                  <Typography
                                    variant="body2"
                                    sx={{ fontWeight: 600 }}
                                    noWrap
                                  >
                                    {deviceTitle}
                                  </Typography>
                                  <Chip
                                    size="small"
                                    variant="outlined"
                                    color={
                                      station.interface.startsWith('cvap')
                                        ? 'secondary'
                                        : 'primary'
                                    }
                                    label={station.bssSsid || station.interface}
                                    sx={{ height: 18, fontSize: '0.68rem' }}
                                  />
                                  {station.osHint &&
                                    station.osHint !== deviceTitle && (
                                      <Chip
                                        size="small"
                                        color="info"
                                        variant="outlined"
                                        label={station.osHint}
                                        sx={{ height: 18, fontSize: '0.66rem' }}
                                      />
                                    )}
                                  {station.isRandomMac && (
                                    <Chip
                                      size="small"
                                      variant="outlined"
                                      label="LAA"
                                      sx={{ height: 18, fontSize: '0.66rem' }}
                                    />
                                  )}
                                </Stack>
                                <Typography
                                  variant="caption"
                                  color="text.secondary"
                                  sx={{ ...mono, display: 'block' }}
                                >
                                  {station.ip ? `${station.ip} · ` : ''}
                                  {station.mac}
                                </Typography>
                                {subtitleParts.length > 0 && (
                                  <Typography
                                    variant="caption"
                                    color="text.secondary"
                                    sx={{ display: 'block' }}
                                  >
                                    {subtitleParts.join(' · ')}
                                  </Typography>
                                )}
                              </TableCell>
                              <TableCell>
                                <Typography
                                  variant="caption"
                                  sx={{ ...mono, display: 'block' }}
                                >
                                  ↓ {formatBytes(station.rxBytes)}
                                </Typography>
                                <Typography
                                  variant="caption"
                                  color="text.secondary"
                                  sx={{ ...mono, display: 'block' }}
                                >
                                  ↑ {formatBytes(station.txBytes)}
                                </Typography>
                              </TableCell>
                              <TableCell align="right">
                                <Stack
                                  direction="row"
                                  spacing={0.25}
                                  sx={{ justifyContent: 'flex-end' }}
                                >
                                  <Tooltip
                                    title={t('ap.overview.renameClient')}
                                  >
                                    <span>
                                      <IconButton
                                        size="small"
                                        disabled={loading || !station.ip}
                                        onClick={() => {
                                          setRenamingStation(station)
                                          setRenameInput(station.hostname || '')
                                        }}
                                      >
                                        <EditOutlined fontSize="small" />
                                      </IconButton>
                                    </span>
                                  </Tooltip>
                                  <Tooltip title={t('ap.overview.pinIp')}>
                                    <span>
                                      <IconButton
                                        size="small"
                                        color={isPinned ? 'primary' : 'default'}
                                        disabled={loading || !station.ip}
                                        onClick={() =>
                                          handlePinStationIp(station)
                                        }
                                      >
                                        <PushPinOutlined fontSize="small" />
                                      </IconButton>
                                    </span>
                                  </Tooltip>
                                  <Tooltip
                                    title={
                                      isBlocked
                                        ? t('ap.overview.unblockClient')
                                        : t('ap.overview.blockClient')
                                    }
                                  >
                                    <IconButton
                                      size="small"
                                      color={isBlocked ? 'error' : 'default'}
                                      disabled={loading}
                                      onClick={() =>
                                        handleToggleBlockStation(station.mac)
                                      }
                                    >
                                      <BlockRounded fontSize="small" />
                                    </IconButton>
                                  </Tooltip>
                                </Stack>
                              </TableCell>
                            </TableRow>
                          )
                        })
                      )}
                    </TableBody>
                  </Table>
                </Panel>

                <Panel
                  title={t('ap.overview.hardening')}
                  action={
                    <Typography
                      variant="caption"
                      color="text.secondary"
                      sx={mono}
                    >
                      {draft.band} · CH {channel}
                    </Typography>
                  }
                >
                  <Stack spacing={1.25}>
                    <Stack
                      direction="row"
                      spacing={0.75}
                      sx={{ flexWrap: 'wrap' }}
                    >
                      {[
                        {
                          ok: Boolean(hardening?.ipv6Blocked),
                          label: 'IPv6',
                          tip: hardening?.ipv6Blocked
                            ? t('ap.overview.hardeningItems.ipv6')
                            : t('ap.overview.hardeningItems.ipv6Fail'),
                        },
                        {
                          ok: Boolean(hardening?.macBssidAligned),
                          label: 'MAC=BSSID',
                          tip: hardening?.macBssidAligned
                            ? t('ap.overview.hardeningItems.mac')
                            : t('ap.overview.hardeningItems.macFail'),
                        },
                        {
                          ok: Boolean(hardening?.nmUnmanaged),
                          label: 'NM',
                          tip: hardening?.nmUnmanaged
                            ? t('ap.overview.hardeningItems.nm')
                            : t('ap.overview.hardeningItems.nmFail'),
                        },
                        {
                          ok: Boolean(hardening?.multiBssLaaValid),
                          label: 'LAA',
                          tip: hardening?.multiBssLaaValid
                            ? t('ap.overview.hardeningItems.laa')
                            : t('ap.overview.hardeningItems.laaFail'),
                        },
                      ].map((item) => (
                        <Tooltip key={item.label} title={item.tip}>
                          <Chip
                            size="small"
                            variant="outlined"
                            color={item.ok ? 'success' : 'warning'}
                            icon={
                              item.ok ? (
                                <CheckCircleRounded fontSize="small" />
                              ) : (
                                <WarningAmberRounded fontSize="small" />
                              )
                            }
                            label={item.label}
                          />
                        </Tooltip>
                      ))}
                    </Stack>

                    <Stack spacing={0.25}>
                      <Typography
                        variant="caption"
                        color="text.secondary"
                        sx={mono}
                      >
                        {t('ap.overview.labels.factoryMac')}:{' '}
                        {hardening?.factoryMac || '—'}
                      </Typography>
                      <Typography
                        variant="caption"
                        color="text.secondary"
                        sx={mono}
                      >
                        {t('ap.overview.labels.activeMac')}:{' '}
                        {hardening?.activePrimaryMac || '—'}
                      </Typography>
                    </Stack>
                  </Stack>
                </Panel>
              </Stack>
            </Grid>
          </Grid>
        )}

        {tab === 'environment' && draft && (
          <Panel
            icon={<RadarRounded color="primary" fontSize="small" />}
            title={t('ap.environment.title')}
            action={
              <Stack
                direction="row"
                spacing={1}
                sx={{ alignItems: 'center', flexWrap: 'wrap' }}
              >
                <ToggleButtonGroup
                  size="small"
                  exclusive
                  value={draft.envMode}
                  onChange={(_, value) => void handleEnvModeChange(_, value)}
                >
                  <ToggleButton value="real">
                    {t('ap.environment.real')}
                  </ToggleButton>
                  <ToggleButton value="simulated">
                    {t('ap.environment.simulated')}
                  </ToggleButton>
                </ToggleButtonGroup>

                {draft.envMode === 'real' ? (
                  <>
                    <FormControl size="small" sx={{ minWidth: 150 }}>
                      <InputLabel>{t('ap.environment.clone')}</InputLabel>
                      <Select
                        label={t('ap.environment.clone')}
                        value={cloneTargetSlotId}
                        onChange={(e) => setCloneTargetSlotId(e.target.value)}
                      >
                        {slots.map((s, idx) => (
                          <MenuItem key={s.id} value={s.id}>
                            BSS #{idx + 1} · {s.ssid}
                          </MenuItem>
                        ))}
                      </Select>
                    </FormControl>
                    <Button
                      size="small"
                      variant="contained"
                      startIcon={<WifiOutlined />}
                      disabled={scanning}
                      onClick={() => void handleScan()}
                    >
                      {scanning
                        ? t('ap.environment.scanning')
                        : t('ap.environment.scan')}
                    </Button>
                  </>
                ) : (
                  <>
                    <FormControlLabel
                      control={
                        <Switch
                          size="small"
                          checked={draft.broadcastFakeBeacons}
                          disabled={loading}
                          onChange={(e) => {
                            const updated = {
                              ...draft,
                              broadcastFakeBeacons: e.target.checked,
                            }
                            setDraft(updated)
                            void persistDraft(updated)
                          }}
                        />
                      }
                      label={t('ap.environment.broadcast')}
                    />
                    <Button
                      size="small"
                      variant="outlined"
                      startIcon={<AutorenewRounded />}
                      disabled={loading}
                      onClick={() => void handleRegenerateSimulated()}
                    >
                      {t('ap.environment.regenerate')}
                    </Button>
                  </>
                )}
              </Stack>
            }
          >
            {draft.envMode === 'real' ? (
              <Stack spacing={1.25}>
                {(snapshot?.scannedWifis ?? []).length > 0 && (
                  <TextField
                    size="small"
                    placeholder={t('ap.environment.searchPlaceholder')}
                    value={wifiQuery}
                    onChange={(e) => setWifiQuery(e.target.value)}
                    slotProps={{
                      input: {
                        startAdornment: (
                          <InputAdornment position="start">
                            <SearchRounded fontSize="small" />
                          </InputAdornment>
                        ),
                      },
                    }}
                    sx={{ maxWidth: 320 }}
                  />
                )}
                <Table size="small" sx={tableSx}>
                  <TableHead>
                    <TableRow>
                      <TableCell>
                        {t('ap.environment.columns.signal')}
                      </TableCell>
                      <TableCell>{t('ap.environment.columns.ssid')}</TableCell>
                      <TableCell>{t('ap.environment.columns.bssid')}</TableCell>
                      <TableCell>
                        {t('ap.environment.columns.vendor')}
                      </TableCell>
                      <TableCell>
                        {t('ap.environment.columns.channel')}
                      </TableCell>
                      <TableCell align="right">
                        {t('ap.environment.columns.actions')}
                      </TableCell>
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {filteredScannedWifis.length === 0 ? (
                      <TableRow>
                        <TableCell colSpan={6} align="center">
                          <Typography
                            variant="body2"
                            color="text.secondary"
                            sx={{ py: 3 }}
                          >
                            {t('ap.environment.empty', {
                              iface:
                                draft.scanInterface ||
                                draft.uplinkInterface ||
                                '—',
                            })}
                          </Typography>
                        </TableCell>
                      </TableRow>
                    ) : (
                      filteredScannedWifis.map((wifi) => (
                        <TableRow
                          key={wifi.bssid}
                          hover
                          sx={{ cursor: 'pointer' }}
                          onClick={() => setSelectedWifi(wifi)}
                        >
                          <TableCell>
                            <SignalCell dbm={wifi.rssiDbm} />
                          </TableCell>
                          <TableCell>{ssidLabel(wifi)}</TableCell>
                          <TableCell sx={mono}>{wifi.bssid}</TableCell>
                          <TableCell>{wifi.vendor}</TableCell>
                          <TableCell sx={mono}>
                            {wifi.channel} · {wifi.band}
                          </TableCell>
                          <TableCell align="right">
                            <Button
                              size="small"
                              startIcon={<ContentCopyRounded />}
                              onClick={(event) => {
                                event.stopPropagation()
                                void handleCloneWifi(wifi.bssid)
                              }}
                            >
                              {t('ap.environment.clone')}
                            </Button>
                          </TableCell>
                        </TableRow>
                      ))
                    )}
                  </TableBody>
                </Table>
              </Stack>
            ) : (
              <Table size="small" sx={tableSx}>
                <TableHead>
                  <TableRow>
                    <TableCell>{t('ap.environment.columns.enabled')}</TableCell>
                    <TableCell>{t('ap.environment.columns.signal')}</TableCell>
                    <TableCell>{t('ap.environment.columns.ssid')}</TableCell>
                    <TableCell>{t('ap.environment.columns.bssid')}</TableCell>
                    <TableCell>{t('ap.environment.columns.vendor')}</TableCell>
                    <TableCell>{t('ap.environment.columns.channel')}</TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {draft.simulatedWifis.map((entry) => (
                    <TableRow key={entry.id} hover>
                      <TableCell>
                        <Switch
                          size="small"
                          checked={entry.enabled}
                          onChange={() =>
                            void handleToggleSimulatedEntry(entry.id)
                          }
                        />
                      </TableCell>
                      <TableCell>
                        <SignalCell dbm={entry.rssiDbm} />
                      </TableCell>
                      <TableCell>{entry.ssid}</TableCell>
                      <TableCell sx={mono}>{entry.bssid}</TableCell>
                      <TableCell>{entry.vendor}</TableCell>
                      <TableCell sx={mono}>{entry.channel}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )}
          </Panel>
        )}
      </Stack>

      <Dialog
        open={Boolean(renamingStation)}
        onClose={() => setRenamingStation(null)}
        maxWidth="xs"
        fullWidth
      >
        <DialogTitle>{t('ap.overview.renameClient')}</DialogTitle>
        <DialogContent dividers>
          {renamingStation && (
            <Stack spacing={1.5}>
              <Typography variant="caption" color="text.secondary" sx={mono}>
                {renamingStation.ip} · {renamingStation.mac}
              </Typography>
              <TextField
                autoFocus
                fullWidth
                size="small"
                label={t('ap.network.dhcp.hostname')}
                value={renameInput}
                onChange={(e) => setRenameInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === 'Enter') handleSaveStationRename()
                }}
                helperText={t('ap.overview.renameHint')}
              />
            </Stack>
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setRenamingStation(null)}>
            {t('ap.fingerprint.close')}
          </Button>
          <Button variant="contained" onClick={handleSaveStationRename}>
            {t('ap.page.actions.save')}
          </Button>
        </DialogActions>
      </Dialog>

      <Dialog
        open={Boolean(selectedWifi)}
        onClose={() => setSelectedWifi(null)}
        maxWidth="sm"
        fullWidth
      >
        <DialogTitle>{t('ap.fingerprint.title')}</DialogTitle>
        <DialogContent dividers>
          {selectedWifi && (
            <Grid container spacing={1.5}>
              <Grid size={{ xs: 6 }}>
                <Typography variant="caption" color="text.secondary">
                  SSID
                </Typography>
                <Typography sx={{ fontWeight: 600 }}>
                  {ssidLabel(selectedWifi)}
                </Typography>
              </Grid>
              <Grid size={{ xs: 6 }}>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.fingerprint.fields.bssid')}
                </Typography>
                <Typography sx={mono}>{selectedWifi.bssid}</Typography>
              </Grid>
              <Grid size={{ xs: 6 }}>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.fingerprint.fields.vendor')}
                </Typography>
                <Typography>{selectedWifi.vendor}</Typography>
              </Grid>
              <Grid size={{ xs: 6 }}>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.fingerprint.fields.bandChannel')}
                </Typography>
                <Typography sx={mono}>
                  {selectedWifi.band} · CH {selectedWifi.channel} ·{' '}
                  {selectedWifi.frequencyMhz} MHz
                </Typography>
              </Grid>
              <Grid size={{ xs: 6 }}>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.fingerprint.fields.rssi')}
                </Typography>
                <SignalCell dbm={selectedWifi.rssiDbm} />
              </Grid>
              <Grid size={{ xs: 6 }}>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.fingerprint.fields.security')}
                </Typography>
                <Typography>{selectedWifi.security}</Typography>
              </Grid>
              <Grid size={{ xs: 12 }}>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.fingerprint.fields.ies')}
                </Typography>
                <Typography variant="body2" sx={{ wordBreak: 'break-all' }}>
                  {selectedWifi.vendorIeSummary}
                </Typography>
              </Grid>
            </Grid>
          )}
        </DialogContent>
        <DialogActions>
          <Button onClick={() => setSelectedWifi(null)}>
            {t('ap.fingerprint.close')}
          </Button>
          {selectedWifi && (
            <Button
              variant="contained"
              startIcon={<ContentCopyRounded />}
              onClick={() => void handleCloneWifi(selectedWifi.bssid)}
            >
              {t('ap.fingerprint.clone')}
            </Button>
          )}
        </DialogActions>
      </Dialog>
    </BasePage>
  )
}

export default ApPage
