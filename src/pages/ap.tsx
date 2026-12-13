import {
  AddRounded,
  AutorenewRounded,
  BugReportOutlined,
  CellTowerRounded,
  CheckCircleOutlineRounded,
  ContentCopyRounded,
  DeleteOutlineRounded,
  DnsOutlined,
  ErrorOutlineRounded,
  InfoOutlined,
  LanOutlined,
  PeopleOutlineRounded,
  PlayArrowRounded,
  RadarRounded,
  RefreshRounded,
  RouterOutlined,
  SecurityOutlined,
  SettingsInputAntennaRounded,
  SpeedRounded,
  StopRounded,
  TimerOutlined,
  VisibilityOffOutlined,
  WifiOutlined,
  WifiTetheringRounded,
} from '@mui/icons-material'
import {
  Alert,
  Box,
  Button,
  Card,
  CardContent,
  Chip,
  Dialog,
  DialogActions,
  DialogContent,
  DialogTitle,
  Divider,
  FormControl,
  FormControlLabel,
  Grid,
  IconButton,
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
  Typography,
  alpha,
} from '@mui/material'
import { useLockFn } from 'ahooks'
import { useCallback, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'

import { BasePage } from '@/components/base'
import type {
  ApConfig_Serialize,
  ApEnvironmentMode,
  ApStateSnapshot,
  ApStateSnapshot_Serialize,
  ConnectedStation,
  ScannedWifiFingerprint,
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

type TabKey = 'overview' | 'wireless' | 'environment' | 'network'
type Tone = 'primary' | 'success' | 'warning' | 'error' | 'info'

const tableSx = {
  '& th': {
    bgcolor: 'action.hover',
    fontWeight: 600,
    whiteSpace: 'nowrap',
    borderBottom: 1,
    borderColor: 'divider',
  },
} as const

const mono = { fontFamily: 'monospace', whiteSpace: 'nowrap' } as const

const channelFrequency = (channel: number) =>
  channel >= 36 ? 5000 + channel * 5 : 2407 + channel * 5

const gatewayOf = (subnet: string) => subnet.split('/')[0]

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

const SignalBars = ({ dbm }: { dbm: number | null | undefined }) => {
  const level = signalLevel(dbm)
  const color =
    level >= 3 ? 'success.main' : level === 2 ? 'warning.main' : 'error.main'
  return (
    <Stack
      direction="row"
      spacing={0.3}
      sx={{ alignItems: 'flex-end', height: 16 }}
    >
      {[1, 2, 3, 4].map((bar) => (
        <Box
          key={bar}
          sx={{
            width: 3.5,
            height: 4 + bar * 3,
            borderRadius: 0.5,
            bgcolor: bar <= level ? color : 'action.disabledBackground',
          }}
        />
      ))}
    </Stack>
  )
}

const SignalCell = ({ dbm }: { dbm: number | null | undefined }) => (
  <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
    <SignalBars dbm={dbm} />
    <Typography variant="body2" sx={mono}>
      {dbm == null ? '—' : `${dbm} dBm`}
    </Typography>
  </Stack>
)

const StatTile = ({
  icon,
  label,
  value,
  hint,
  tone = 'primary',
}: {
  icon: React.ReactNode
  label: string
  value: string
  hint?: string
  tone?: Tone
}) => (
  <Box
    sx={(theme) => ({
      display: 'flex',
      alignItems: 'center',
      gap: 1,
      minWidth: 0,
      p: 1,
      borderRadius: 2,
      bgcolor: alpha(theme.palette[tone].main, 0.05),
      border: `1px solid ${alpha(theme.palette[tone].main, 0.16)}`,
    })}
  >
    <Box
      sx={(theme) => ({
        width: 32,
        height: 32,
        borderRadius: '50%',
        display: 'grid',
        placeItems: 'center',
        flex: '0 0 auto',
        bgcolor: alpha(theme.palette[tone].main, 0.12),
        color: theme.palette[tone].main,
      })}
    >
      {icon}
    </Box>
    <Box sx={{ minWidth: 0 }}>
      <Typography variant="caption" color="text.secondary" noWrap>
        {label}
      </Typography>
      <Typography variant="body2" sx={{ fontWeight: 600 }} noWrap>
        {value}
      </Typography>
      {hint && (
        <Typography variant="caption" color="text.secondary" noWrap>
          {hint}
        </Typography>
      )}
    </Box>
  </Box>
)

const SectionCard = ({
  icon,
  title,
  subtitle,
  action,
  children,
}: {
  icon: React.ReactNode
  title: string
  subtitle?: string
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
          flexWrap: 'wrap',
          gap: 1,
          mb: 1.5,
        }}
      >
        <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
          {icon}
          <Box>
            <Typography
              variant="subtitle1"
              sx={{ fontWeight: 600, lineHeight: 1.25 }}
            >
              {title}
            </Typography>
            {subtitle && (
              <Typography variant="caption" color="text.secondary">
                {subtitle}
              </Typography>
            )}
          </Box>
        </Stack>
        {action}
      </Stack>
      {children}
    </CardContent>
  </Card>
)

const HardeningItem = ({ ok, label }: { ok: boolean; label: string }) => (
  <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
    {ok ? (
      <CheckCircleOutlineRounded color="success" fontSize="small" />
    ) : (
      <ErrorOutlineRounded color="warning" fontSize="small" />
    )}
    <Typography variant="body2">{label}</Typography>
  </Stack>
)

const ApPage = () => {
  const { t } = useTranslation()
  const [tab, setTab] = useState<TabKey>('overview')
  const [snapshot, setSnapshot] = useState<ApStateSnapshot | null>(null)
  const [draft, setDraft] = useState<ApConfig_Serialize | null>(null)
  const [loading, setLoading] = useState(false)
  const [scanning, setScanning] = useState(false)
  const [now, setNow] = useState(() => Date.now())
  const [selectedWifi, setSelectedWifi] =
    useState<ScannedWifiFingerprint | null>(null)
  const [upstreamsText, setUpstreamsText] = useState('')
  const [newLease, setNewLease] = useState({
    mac: '',
    ip: '',
    hostname: '',
  })
  const [newHost, setNewHost] = useState({ domain: '', ip: '' })
  const [newBlockedMac, setNewBlockedMac] = useState('')

  const syncSnapshot = useCallback((next: ApStateSnapshot_Serialize) => {
    setSnapshot(next)
    setDraft(next.config)
    setUpstreamsText(next.config.dns.upstreams.join(', '))
  }, [])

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
    if (!isRunning) return
    const timer = window.setInterval(() => setNow(Date.now()), 1000)
    return () => window.clearInterval(timer)
  }, [isRunning])

  // Live station/clients data while the overview tab is visible; it never
  // overwrites the editable draft.
  useEffect(() => {
    if (!isRunning || tab !== 'overview') return
    let cancelled = false
    let busy = false
    const timer = window.setInterval(async () => {
      if (busy || document.visibilityState !== 'visible') return
      busy = true
      try {
        const next = await apGetState()
        if (!cancelled) setSnapshot(next)
      } catch {
        // Keep the last snapshot; transient polling errors are not actionable.
      } finally {
        busy = false
      }
    }, 5000)
    return () => {
      cancelled = true
      window.clearInterval(timer)
    }
  }, [isRunning, tab])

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

  const handleSave = useLockFn(async () => {
    if (!draft) return
    setLoading(true)
    try {
      const next = await apSaveConfig(draft)
      syncSnapshot(next)
      showNotice.success(t('ap.notices.saved'))
    } catch (err) {
      showNotice.error(err)
    } finally {
      setLoading(false)
    }
  })

  const handleRotate = useLockFn(async () => {
    setLoading(true)
    try {
      const next = await apRotateIdentity(null, null)
      syncSnapshot(next)
      showNotice.success(
        t('ap.notices.rotated', {
          ssid: next.config.dynamicSlot.ssid,
          bssid: next.config.dynamicSlot.bssid,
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
        if (draft) {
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
      const next = await apCloneScannedFingerprint(bssid)
      syncSnapshot(next)
      setSelectedWifi(null)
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
        ...draft.dns.hosts.filter((host) => host.domain !== domain),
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
          (lease) => lease.mac.toLowerCase() !== mac.toLowerCase(),
        ),
        { mac, ip, hostname },
      ],
    })
    setNewLease({ mac: '', ip: '', hostname: '' })
  }

  const addBlockedMac = () => {
    const mac = newBlockedMac.trim()
    if (!draft || !mac) return
    const exists = draft.access.blockedMacs.some(
      (item) => item.toLowerCase() === mac.toLowerCase(),
    )
    if (!exists) {
      updateAccess({ blockedMacs: [...draft.access.blockedMacs, mac] })
    }
    setNewBlockedMac('')
  }

  const hardening = snapshot?.status.hardening
  const status = snapshot?.status
  const channels = draft?.band === '2.4GHz' ? CHANNELS_2G : CHANNELS_5G
  const stations: ConnectedStation[] = status?.connectedStations ?? []
  const channel = draft?.channel ?? 0
  const ssidLabel = (wifi: ScannedWifiFingerprint) => {
    if (wifi.ssid) return wifi.ssid
    if (
      draft &&
      wifi.bssid.toLowerCase() === draft.hiddenSlot.bssid.toLowerCase()
    ) {
      return draft.hiddenSlot.ssid
    }
    return t('ap.environment.unknownSsid')
  }

  const header = (
    <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
      <Button
        size="small"
        variant="outlined"
        startIcon={<AutorenewRounded />}
        disabled={loading || !draft}
        onClick={() => void handleRotate()}
      >
        {t('ap.page.actions.newEnvironment')}
      </Button>
      <Button
        size="small"
        variant="outlined"
        startIcon={<RefreshRounded />}
        disabled={loading}
        onClick={() => void loadState()}
      >
        {t('ap.page.actions.refresh')}
      </Button>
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
      <Stack spacing={2} sx={{ pb: 2 }}>
        {status?.lastError && (
          <Alert severity="error" onClose={undefined}>
            {status.lastError}
          </Alert>
        )}

        {/* Status hero: concrete runtime values first, like a router status page. */}
        <Card
          variant="outlined"
          sx={(theme) => ({
            borderRadius: 2,
            borderColor: isRunning
              ? alpha(theme.palette.success.main, 0.45)
              : 'divider',
            background: isRunning
              ? `linear-gradient(120deg, ${alpha(theme.palette.success.main, 0.08)}, transparent 55%)`
              : undefined,
          })}
        >
          <CardContent sx={{ p: 2, '&:last-child': { pb: 2 } }}>
            <Stack
              direction="row"
              sx={{
                justifyContent: 'space-between',
                alignItems: 'center',
                flexWrap: 'wrap',
                gap: 2,
                mb: 2,
              }}
            >
              <Stack
                direction="row"
                spacing={1.5}
                sx={{ alignItems: 'center' }}
              >
                <Box
                  sx={(theme) => ({
                    width: 48,
                    height: 48,
                    borderRadius: '50%',
                    display: 'grid',
                    placeItems: 'center',
                    color: isRunning
                      ? theme.palette.success.main
                      : theme.palette.text.disabled,
                    bgcolor: isRunning
                      ? alpha(theme.palette.success.main, 0.12)
                      : 'action.hover',
                  })}
                >
                  <WifiTetheringRounded />
                </Box>
                <Box>
                  <Stack
                    direction="row"
                    spacing={1}
                    sx={{ alignItems: 'center' }}
                  >
                    <Typography variant="h6" sx={{ fontWeight: 700 }}>
                      {isRunning
                        ? t('ap.hardware.status.running')
                        : t('ap.hardware.status.stopped')}
                    </Typography>
                    <Chip
                      size="small"
                      color={isRunning ? 'success' : 'default'}
                      variant={isRunning ? 'filled' : 'outlined'}
                      label={`${draft?.apInterface || '—'} · ${
                        status?.activeApDriver || '—'
                      }`}
                    />
                  </Stack>
                  <Typography variant="body2" color="text.secondary" sx={mono}>
                    {draft?.dynamicSlot.ssid || '—'} ·{' '}
                    {draft?.dynamicSlot.bssid || '—'}
                  </Typography>
                </Box>
              </Stack>
              <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
                <Chip
                  size="small"
                  icon={<SecurityOutlined />}
                  color={hardening?.ipv6Blocked ? 'success' : 'warning'}
                  variant="outlined"
                  label={t('ap.overview.hardeningItems.ipv6')}
                />
                <Chip
                  size="small"
                  color={hardening?.macBssidAligned ? 'success' : 'warning'}
                  variant="outlined"
                  label={t('ap.overview.hardeningItems.mac')}
                />
                <Chip
                  size="small"
                  color={hardening?.nmUnmanaged ? 'success' : 'warning'}
                  variant="outlined"
                  label={t('ap.overview.hardeningItems.nm')}
                />
              </Stack>
            </Stack>

            <Grid container spacing={1}>
              <Grid size={{ xs: 6, md: 2 }}>
                <StatTile
                  icon={<CellTowerRounded fontSize="small" />}
                  label={t('ap.status.channel')}
                  value={
                    channel
                      ? `${channel} · ${channelFrequency(channel)} MHz`
                      : '—'
                  }
                  hint={draft?.band}
                />
              </Grid>
              <Grid size={{ xs: 6, md: 2 }}>
                <StatTile
                  icon={<SpeedRounded fontSize="small" />}
                  label={t('ap.status.txPower')}
                  value={`${draft?.txPowerDbm ?? 0} dBm`}
                  hint="802.11ac · 20 MHz"
                  tone="info"
                />
              </Grid>
              <Grid size={{ xs: 6, md: 2 }}>
                <StatTile
                  icon={<PeopleOutlineRounded fontSize="small" />}
                  label={t('ap.status.clients')}
                  value={String(stations.length)}
                  hint={t('ap.overview.stations')}
                  tone="success"
                />
              </Grid>
              <Grid size={{ xs: 6, md: 2 }}>
                <StatTile
                  icon={<TimerOutlined fontSize="small" />}
                  label={t('ap.status.uptime')}
                  value={
                    isRunning
                      ? formatUptime(status?.startedAt ?? null, now)
                      : '—'
                  }
                  tone="warning"
                />
              </Grid>
              <Grid size={{ xs: 6, md: 2 }}>
                <StatTile
                  icon={<RadarRounded fontSize="small" />}
                  label={t('ap.status.environment')}
                  value={
                    draft?.envMode === 'simulated'
                      ? t('ap.status.envSimulated')
                      : t('ap.status.envReal')
                  }
                  hint={
                    draft?.envMode === 'simulated'
                      ? t('ap.status.injectorState', {
                          state: status?.beaconInjectorRunning
                            ? t('ap.status.injectorOn')
                            : t('ap.status.injectorOff'),
                        })
                      : undefined
                  }
                />
              </Grid>
              <Grid size={{ xs: 6, md: 2 }}>
                <StatTile
                  icon={<LanOutlined fontSize="small" />}
                  label={t('ap.status.uplink')}
                  value={draft?.uplinkInterface || '—'}
                  hint={t('ap.status.clientsHint', {
                    count: stations.length,
                  })}
                  tone="info"
                />
              </Grid>
            </Grid>
          </CardContent>
        </Card>

        <Tabs
          value={tab}
          onChange={(_, value: TabKey) => setTab(value)}
          variant="scrollable"
          allowScrollButtonsMobile
          sx={{ borderBottom: 1, borderColor: 'divider' }}
        >
          <Tab value="overview" label={t('ap.tabs.overview')} />
          <Tab value="wireless" label={t('ap.tabs.wireless')} />
          <Tab value="environment" label={t('ap.tabs.environment')} />
          <Tab value="network" label={t('ap.tabs.network')} />
        </Tabs>

        {tab === 'overview' && (
          <>
            <SectionCard
              icon={<RouterOutlined color="primary" fontSize="small" />}
              title={t('ap.overview.interfaces')}
              action={
                <Chip
                  size="small"
                  label={`${draft?.band ?? '—'} · ${t('ap.status.channel')} ${channel}`}
                />
              }
            >
              <Table size="small" sx={tableSx}>
                <TableHead>
                  <TableRow>
                    <TableCell>{t('ap.overview.columns.role')}</TableCell>
                    <TableCell>{t('ap.overview.columns.interface')}</TableCell>
                    <TableCell>{t('ap.overview.columns.ssid')}</TableCell>
                    <TableCell>{t('ap.overview.columns.bssid')}</TableCell>
                    <TableCell>{t('ap.overview.columns.channel')}</TableCell>
                    <TableCell>{t('ap.overview.columns.security')}</TableCell>
                    <TableCell>{t('ap.overview.columns.gateway')}</TableCell>
                    <TableCell>{t('ap.overview.columns.state')}</TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {draft && (
                    <>
                      <TableRow hover>
                        <TableCell>
                          <Chip
                            size="small"
                            color="primary"
                            label={t('ap.overview.roles.primary')}
                          />
                        </TableCell>
                        <TableCell sx={mono}>{draft.apInterface}</TableCell>
                        <TableCell>
                          <Stack
                            direction="row"
                            spacing={0.5}
                            sx={{ alignItems: 'center' }}
                          >
                            <WifiOutlined fontSize="small" />
                            <Typography variant="body2">
                              {draft.dynamicSlot.ssid}
                            </Typography>
                          </Stack>
                        </TableCell>
                        <TableCell sx={mono}>
                          {draft.dynamicSlot.bssid}
                        </TableCell>
                        <TableCell sx={mono}>{channel}</TableCell>
                        <TableCell>WPA2-PSK</TableCell>
                        <TableCell sx={mono}>
                          {gatewayOf(draft.dynamicSlot.subnet)}
                        </TableCell>
                        <TableCell>
                          <Chip
                            size="small"
                            variant="outlined"
                            color={isRunning ? 'success' : 'default'}
                            label={
                              isRunning
                                ? t('ap.overview.states.up')
                                : t('ap.overview.states.down')
                            }
                          />
                        </TableCell>
                      </TableRow>
                      <TableRow hover>
                        <TableCell>
                          <Chip
                            size="small"
                            color="secondary"
                            label={t('ap.overview.roles.hidden')}
                          />
                        </TableCell>
                        <TableCell sx={mono}>cvap0</TableCell>
                        <TableCell>
                          <Stack
                            direction="row"
                            spacing={0.5}
                            sx={{ alignItems: 'center' }}
                          >
                            <Typography variant="body2">
                              {draft.hiddenSlot.ssid}
                            </Typography>
                            <Chip
                              size="small"
                              variant="outlined"
                              label={t('ap.overview.states.notBroadcast')}
                            />
                          </Stack>
                        </TableCell>
                        <TableCell sx={mono}>
                          {draft.hiddenSlot.bssid}
                        </TableCell>
                        <TableCell sx={mono}>{channel}</TableCell>
                        <TableCell>WPA2-PSK</TableCell>
                        <TableCell sx={mono}>
                          {gatewayOf(draft.hiddenSlot.subnet)}
                        </TableCell>
                        <TableCell>
                          <Chip
                            size="small"
                            variant="outlined"
                            color={
                              !draft.hiddenSlot.enabled
                                ? 'default'
                                : isRunning
                                  ? 'success'
                                  : 'default'
                            }
                            label={
                              !draft.hiddenSlot.enabled
                                ? t('ap.overview.states.disabled')
                                : isRunning
                                  ? t('ap.overview.states.up')
                                  : t('ap.overview.states.down')
                            }
                          />
                        </TableCell>
                      </TableRow>
                    </>
                  )}
                </TableBody>
              </Table>
            </SectionCard>

            <SectionCard
              icon={<PeopleOutlineRounded color="primary" fontSize="small" />}
              title={t('ap.overview.stations')}
              subtitle={t('ap.overview.stationsHint')}
              action={
                <Chip
                  size="small"
                  color={stations.length > 0 ? 'success' : 'default'}
                  label={`${stations.length}`}
                />
              }
            >
              <Table size="small" sx={tableSx}>
                <TableHead>
                  <TableRow>
                    <TableCell>{t('ap.overview.columns.signal')}</TableCell>
                    <TableCell>{t('ap.overview.columns.hostname')}</TableCell>
                    <TableCell>{t('ap.overview.columns.mac')}</TableCell>
                    <TableCell>{t('ap.overview.columns.ip')}</TableCell>
                    <TableCell>{t('ap.overview.columns.interface')}</TableCell>
                    <TableCell>{t('ap.overview.columns.rx')}</TableCell>
                    <TableCell>{t('ap.overview.columns.tx')}</TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {stations.length === 0 ? (
                    <TableRow>
                      <TableCell colSpan={7} align="center">
                        <Typography
                          variant="body2"
                          color="text.secondary"
                          sx={{ py: 2 }}
                        >
                          {isRunning
                            ? t('ap.overview.emptyStations')
                            : t('ap.overview.stoppedStations')}
                        </Typography>
                      </TableCell>
                    </TableRow>
                  ) : (
                    stations.map((station) => (
                      <TableRow
                        key={`${station.interface}-${station.mac}`}
                        hover
                      >
                        <TableCell>
                          <SignalCell dbm={station.signalDbm} />
                        </TableCell>
                        <TableCell>{station.hostname || '—'}</TableCell>
                        <TableCell sx={mono}>{station.mac}</TableCell>
                        <TableCell sx={mono}>{station.ip || '—'}</TableCell>
                        <TableCell sx={mono}>{station.interface}</TableCell>
                        <TableCell sx={mono}>
                          {formatBytes(station.rxBytes)}
                        </TableCell>
                        <TableCell sx={mono}>
                          {formatBytes(station.txBytes)}
                        </TableCell>
                      </TableRow>
                    ))
                  )}
                </TableBody>
              </Table>
            </SectionCard>

            <SectionCard
              icon={<SecurityOutlined color="primary" fontSize="small" />}
              title={t('ap.overview.hardening')}
            >
              <Grid container spacing={1.5}>
                <Grid size={{ xs: 12, sm: 6, md: 3 }}>
                  <HardeningItem
                    ok={Boolean(hardening?.ipv6Blocked)}
                    label={
                      hardening?.ipv6Blocked
                        ? t('ap.overview.hardeningItems.ipv6')
                        : t('ap.overview.hardeningItems.ipv6Fail')
                    }
                  />
                </Grid>
                <Grid size={{ xs: 12, sm: 6, md: 3 }}>
                  <HardeningItem
                    ok={Boolean(hardening?.macBssidAligned)}
                    label={
                      hardening?.macBssidAligned
                        ? t('ap.overview.hardeningItems.mac')
                        : t('ap.overview.hardeningItems.macFail')
                    }
                  />
                </Grid>
                <Grid size={{ xs: 12, sm: 6, md: 3 }}>
                  <HardeningItem
                    ok={Boolean(hardening?.nmUnmanaged)}
                    label={
                      hardening?.nmUnmanaged
                        ? t('ap.overview.hardeningItems.nm')
                        : t('ap.overview.hardeningItems.nmFail')
                    }
                  />
                </Grid>
                <Grid size={{ xs: 12, sm: 6, md: 3 }}>
                  <HardeningItem
                    ok={Boolean(hardening?.multiBssLaaValid)}
                    label={
                      hardening?.multiBssLaaValid
                        ? t('ap.overview.hardeningItems.laa')
                        : t('ap.overview.hardeningItems.laaFail')
                    }
                  />
                </Grid>
              </Grid>
              <Divider sx={{ my: 1.5 }} />
              <Grid container spacing={1}>
                <Grid size={{ xs: 12, sm: 3 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.overview.labels.factoryMac')}
                  </Typography>
                  <Typography variant="body2" sx={mono}>
                    {hardening?.factoryMac || '—'}
                  </Typography>
                </Grid>
                <Grid size={{ xs: 12, sm: 3 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.overview.labels.activeMac')}
                  </Typography>
                  <Typography variant="body2" sx={mono}>
                    {hardening?.activePrimaryMac || '—'}
                  </Typography>
                </Grid>
                <Grid size={{ xs: 12, sm: 3 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.overview.labels.hiddenBssid')}
                  </Typography>
                  <Typography variant="body2" sx={mono}>
                    {hardening?.activeHiddenBssid || '—'}
                  </Typography>
                </Grid>
                <Grid size={{ xs: 12, sm: 3 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.overview.labels.driver')}
                  </Typography>
                  <Typography variant="body2" sx={mono}>
                    {status?.activeApDriver || '—'}
                  </Typography>
                </Grid>
              </Grid>
            </SectionCard>
          </>
        )}

        {tab === 'wireless' && draft && (
          <>
            <SectionCard
              icon={
                <SettingsInputAntennaRounded color="primary" fontSize="small" />
              }
              title={t('ap.wireless.hardware')}
              action={
                <Button
                  size="small"
                  variant="contained"
                  disabled={loading}
                  onClick={() => void handleSave()}
                >
                  {t('ap.page.actions.save')}
                </Button>
              }
            >
              <Grid container spacing={1.5}>
                <Grid size={{ xs: 12, md: 4 }}>
                  <FormControl fullWidth size="small">
                    <InputLabel>{t('ap.wireless.apAdapter')}</InputLabel>
                    <Select
                      label={t('ap.wireless.apAdapter')}
                      value={draft.apInterface}
                      onChange={(e) =>
                        setDraft({ ...draft, apInterface: e.target.value })
                      }
                    >
                      {(snapshot?.nics ?? []).map((nic) => (
                        <MenuItem key={nic.name} value={nic.name}>
                          {nic.name} · {nic.driver || '-'}
                          {nic.isSupportedAp
                            ? ` · ${t('ap.wireless.supported')}`
                            : ''}
                        </MenuItem>
                      ))}
                    </Select>
                  </FormControl>
                </Grid>
                <Grid size={{ xs: 12, md: 4 }}>
                  <FormControl fullWidth size="small">
                    <InputLabel>{t('ap.wireless.uplinkAdapter')}</InputLabel>
                    <Select
                      label={t('ap.wireless.uplinkAdapter')}
                      value={draft.uplinkInterface}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          uplinkInterface: e.target.value,
                          scanInterface: e.target.value,
                        })
                      }
                    >
                      {(snapshot?.nics ?? []).map((nic) => (
                        <MenuItem key={nic.name} value={nic.name}>
                          {nic.name} · {nic.driver || '-'}
                          {nic.isUplink
                            ? ` · ${t('ap.wireless.uplinkTag')}`
                            : ''}
                        </MenuItem>
                      ))}
                    </Select>
                  </FormControl>
                </Grid>
                <Grid size={{ xs: 12, md: 4 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.wireless.factoryMac', {
                      mac: hardening?.factoryMac || '—',
                    })}
                  </Typography>
                  <Typography variant="body2" sx={mono}>
                    {hardening?.activePrimaryMac || '—'}
                  </Typography>
                  <Typography variant="caption" color="text.secondary">
                    {status?.activeApDriver || '—'}
                  </Typography>
                </Grid>
              </Grid>
            </SectionCard>

            <Grid container spacing={2}>
              <Grid size={{ xs: 12, md: 7 }}>
                <SectionCard
                  icon={
                    <WifiTetheringRounded color="primary" fontSize="small" />
                  }
                  title={t('ap.wireless.primary')}
                  subtitle={t('ap.wireless.primaryHint')}
                >
                  <Grid container spacing={1.5}>
                    <Grid size={{ xs: 12, sm: 6 }}>
                      <TextField
                        fullWidth
                        size="small"
                        label={t('ap.wireless.fields.ssid')}
                        value={draft.dynamicSlot.ssid}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            dynamicSlot: {
                              ...draft.dynamicSlot,
                              ssid: e.target.value,
                            },
                          })
                        }
                      />
                    </Grid>
                    <Grid size={{ xs: 12, sm: 6 }}>
                      <TextField
                        fullWidth
                        size="small"
                        label={t('ap.wireless.fields.password')}
                        value={draft.dynamicSlot.password}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            dynamicSlot: {
                              ...draft.dynamicSlot,
                              password: e.target.value,
                            },
                          })
                        }
                      />
                    </Grid>
                    <Grid size={{ xs: 12, sm: 6 }}>
                      <TextField
                        fullWidth
                        size="small"
                        label={t('ap.wireless.fields.bssid')}
                        value={draft.dynamicSlot.bssid}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            dynamicSlot: {
                              ...draft.dynamicSlot,
                              bssid: e.target.value,
                            },
                          })
                        }
                      />
                    </Grid>
                    <Grid size={{ xs: 12, sm: 6 }}>
                      <TextField
                        fullWidth
                        size="small"
                        label={t('ap.wireless.fields.subnet')}
                        value={draft.dynamicSlot.subnet}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            dynamicSlot: {
                              ...draft.dynamicSlot,
                              subnet: e.target.value,
                            },
                          })
                        }
                      />
                    </Grid>
                    <Grid size={{ xs: 6, sm: 3 }}>
                      <FormControl fullWidth size="small">
                        <InputLabel>{t('ap.wireless.fields.brand')}</InputLabel>
                        <Select
                          label={t('ap.wireless.fields.brand')}
                          value={draft.dynamicSlot.brandId}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              dynamicSlot: {
                                ...draft.dynamicSlot,
                                brandId: e.target.value,
                              },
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
                      <FormControl fullWidth size="small">
                        <InputLabel>
                          {t('ap.wireless.fields.country')}
                        </InputLabel>
                        <Select
                          label={t('ap.wireless.fields.country')}
                          value={draft.countryCode}
                          onChange={(e) =>
                            setDraft({ ...draft, countryCode: e.target.value })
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
                    <Grid size={{ xs: 6, sm: 3 }}>
                      <FormControl fullWidth size="small">
                        <InputLabel>{t('ap.wireless.fields.band')}</InputLabel>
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
                    <Grid size={{ xs: 6, sm: 3 }}>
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
                              {value} · {channelFrequency(value)} MHz
                            </MenuItem>
                          ))}
                        </Select>
                      </FormControl>
                    </Grid>
                    <Grid size={{ xs: 12 }}>
                      <Typography variant="caption" color="text.secondary">
                        {t('ap.wireless.fields.txPower', {
                          value: draft.txPowerDbm,
                        })}
                      </Typography>
                      <Slider
                        size="small"
                        min={3}
                        max={20}
                        value={draft.txPowerDbm}
                        onChange={(_, value) =>
                          setDraft({
                            ...draft,
                            txPowerDbm: Array.isArray(value) ? value[0] : value,
                          })
                        }
                      />
                    </Grid>
                    <Grid size={{ xs: 12 }}>
                      <Stack
                        direction="row"
                        spacing={2}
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
                    </Grid>
                  </Grid>
                </SectionCard>
              </Grid>

              <Grid size={{ xs: 12, md: 5 }}>
                <SectionCard
                  icon={
                    <VisibilityOffOutlined color="secondary" fontSize="small" />
                  }
                  title={t('ap.wireless.hidden')}
                  subtitle={t('ap.wireless.hiddenHint')}
                  action={
                    <Switch
                      size="small"
                      checked={draft.hiddenSlot.enabled}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          hiddenSlot: {
                            ...draft.hiddenSlot,
                            enabled: e.target.checked,
                          },
                        })
                      }
                    />
                  }
                >
                  <Stack spacing={1.5}>
                    <TextField
                      fullWidth
                      size="small"
                      label={t('ap.wireless.hiddenFields.ssid')}
                      value={draft.hiddenSlot.ssid}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          hiddenSlot: {
                            ...draft.hiddenSlot,
                            ssid: e.target.value,
                          },
                        })
                      }
                    />
                    <FormControlLabel
                      control={
                        <Switch
                          size="small"
                          checked={draft.hiddenSlot.hidden}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              hiddenSlot: {
                                ...draft.hiddenSlot,
                                hidden: e.target.checked,
                              },
                            })
                          }
                        />
                      }
                      label={t('ap.wireless.hiddenFields.keepHidden')}
                    />
                    <TextField
                      fullWidth
                      size="small"
                      label={t('ap.wireless.hiddenFields.password')}
                      value={draft.hiddenSlot.password}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          hiddenSlot: {
                            ...draft.hiddenSlot,
                            password: e.target.value,
                          },
                        })
                      }
                    />
                    <Stack spacing={0.25}>
                      <TextField
                        fullWidth
                        size="small"
                        label={t('ap.wireless.hiddenFields.bssid')}
                        value={draft.hiddenSlot.bssid}
                        slotProps={{ input: { readOnly: true } }}
                      />
                      <Typography variant="caption" color="text.secondary">
                        {t('ap.wireless.hiddenFields.bssidNote')}
                      </Typography>
                    </Stack>
                    <TextField
                      fullWidth
                      size="small"
                      label={t('ap.wireless.hiddenFields.subnet')}
                      value={draft.hiddenSlot.subnet}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          hiddenSlot: {
                            ...draft.hiddenSlot,
                            subnet: e.target.value,
                          },
                        })
                      }
                    />
                    <Alert severity="info" sx={{ py: 0 }}>
                      {t('ap.wireless.hiddenNote')}
                    </Alert>
                  </Stack>
                </SectionCard>
              </Grid>
            </Grid>
          </>
        )}

        {tab === 'environment' && draft && (
          <SectionCard
            icon={<RadarRounded color="primary" fontSize="small" />}
            title={t('ap.environment.title')}
            action={
              <Stack direction="row" spacing={1}>
                <ToggleButtonGroup
                  size="small"
                  exclusive
                  value={draft.envMode}
                  onChange={(_, value) => void handleEnvModeChange(_, value)}
                >
                  <ToggleButton value="real">
                    <WifiOutlined fontSize="small" sx={{ mr: 0.5 }} />
                    {t('ap.environment.real')}
                  </ToggleButton>
                  <ToggleButton value="simulated">
                    <RadarRounded fontSize="small" sx={{ mr: 0.5 }} />
                    {t('ap.environment.simulated')}
                  </ToggleButton>
                </ToggleButtonGroup>
                {draft.envMode === 'real' ? (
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
                ) : (
                  <Button
                    size="small"
                    variant="outlined"
                    startIcon={<AutorenewRounded />}
                    disabled={loading}
                    onClick={() => void handleRegenerateSimulated()}
                  >
                    {t('ap.environment.regenerate')}
                  </Button>
                )}
              </Stack>
            }
          >
            <Alert severity="info" icon={<InfoOutlined />} sx={{ mb: 1.5 }}>
              {draft.envMode === 'real'
                ? t('ap.environment.realHint')
                : t('ap.environment.simulatedHint')}
            </Alert>

            {draft.envMode === 'simulated' && (
              <Stack
                direction="row"
                sx={{ alignItems: 'center', justifyContent: 'flex-end', mb: 1 }}
              >
                <FormControlLabel
                  control={
                    <Switch
                      size="small"
                      checked={draft.broadcastFakeBeacons}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          broadcastFakeBeacons: e.target.checked,
                        })
                      }
                    />
                  }
                  label={t('ap.environment.broadcast')}
                />
              </Stack>
            )}

            {draft.envMode === 'real' ? (
              <Table size="small" sx={tableSx}>
                <TableHead>
                  <TableRow>
                    <TableCell>{t('ap.environment.columns.signal')}</TableCell>
                    <TableCell>{t('ap.environment.columns.ssid')}</TableCell>
                    <TableCell>{t('ap.environment.columns.bssid')}</TableCell>
                    <TableCell>{t('ap.environment.columns.vendor')}</TableCell>
                    <TableCell>{t('ap.environment.columns.channel')}</TableCell>
                    <TableCell>
                      {t('ap.environment.columns.security')}
                    </TableCell>
                    <TableCell align="right">
                      {t('ap.environment.columns.actions')}
                    </TableCell>
                  </TableRow>
                </TableHead>
                <TableBody>
                  {(snapshot?.scannedWifis ?? []).length === 0 ? (
                    <TableRow>
                      <TableCell colSpan={7} align="center">
                        <Typography
                          variant="body2"
                          color="text.secondary"
                          sx={{ py: 2 }}
                        >
                          {t('ap.environment.empty', {
                            iface: draft.scanInterface || '—',
                          })}
                        </Typography>
                      </TableCell>
                    </TableRow>
                  ) : (
                    (snapshot?.scannedWifis ?? []).map((wifi) => (
                      <TableRow
                        key={wifi.bssid}
                        hover
                        sx={{ cursor: 'pointer' }}
                        onClick={() => setSelectedWifi(wifi)}
                      >
                        <TableCell>
                          <SignalCell dbm={wifi.rssiDbm} />
                        </TableCell>
                        <TableCell>
                          {ssidLabel(wifi)}
                          {wifi.hidden && (
                            <Chip
                              size="small"
                              variant="outlined"
                              label={t('ap.environment.hidden')}
                              sx={{ ml: 0.5 }}
                            />
                          )}
                        </TableCell>
                        <TableCell sx={mono}>{wifi.bssid}</TableCell>
                        <TableCell>{wifi.vendor}</TableCell>
                        <TableCell sx={mono}>
                          {wifi.channel} · {wifi.frequencyMhz} MHz
                        </TableCell>
                        <TableCell>{wifi.security}</TableCell>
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
                    <TableCell>
                      {t('ap.environment.columns.security')}
                    </TableCell>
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
                      <TableCell>
                        <Typography variant="body2">{entry.vendor}</Typography>
                        <Typography variant="caption" color="text.secondary">
                          {entry.wpsModel}
                        </Typography>
                      </TableCell>
                      <TableCell sx={mono}>{entry.channel}</TableCell>
                      <TableCell>{entry.security}</TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            )}
          </SectionCard>
        )}

        {tab === 'network' && draft && (
          <>
            <SectionCard
              icon={<DnsOutlined color="primary" fontSize="small" />}
              title={t('ap.network.dns.title')}
              subtitle={t('ap.network.dns.hint')}
            >
              <Stack spacing={2}>
                <TextField
                  fullWidth
                  size="small"
                  multiline
                  minRows={2}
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
                  helperText={t('ap.network.dns.upstreamsHint')}
                />
                <Box>
                  <Typography variant="subtitle2">
                    {t('ap.network.dns.hosts')}
                  </Typography>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.network.dns.hostsHint')}
                  </Typography>
                </Box>
                <Table size="small" sx={tableSx}>
                  <TableHead>
                    <TableRow>
                      <TableCell>{t('ap.network.dns.domain')}</TableCell>
                      <TableCell>{t('ap.network.dns.ip')}</TableCell>
                      <TableCell align="right" />
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {draft.dns.hosts.length === 0 ? (
                      <TableRow>
                        <TableCell colSpan={3} align="center">
                          <Typography
                            variant="body2"
                            color="text.secondary"
                            sx={{ py: 1 }}
                          >
                            {t('ap.network.empty')}
                          </Typography>
                        </TableCell>
                      </TableRow>
                    ) : (
                      draft.dns.hosts.map((host, index) => (
                        <TableRow key={host.domain} hover>
                          <TableCell sx={mono}>{host.domain}</TableCell>
                          <TableCell sx={mono}>{host.ip}</TableCell>
                          <TableCell align="right">
                            <IconButton
                              size="small"
                              onClick={() =>
                                updateDns({
                                  hosts: draft.dns.hosts.filter(
                                    (_, itemIndex) => itemIndex !== index,
                                  ),
                                })
                              }
                            >
                              <DeleteOutlineRounded fontSize="small" />
                            </IconButton>
                          </TableCell>
                        </TableRow>
                      ))
                    )}
                  </TableBody>
                </Table>
                <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
                  <TextField
                    size="small"
                    label={t('ap.network.dns.domain')}
                    value={newHost.domain}
                    onChange={(event) =>
                      setNewHost({ ...newHost, domain: event.target.value })
                    }
                    sx={{ flex: '1 1 200px' }}
                  />
                  <TextField
                    size="small"
                    label={t('ap.network.dns.ip')}
                    value={newHost.ip}
                    onChange={(event) =>
                      setNewHost({ ...newHost, ip: event.target.value })
                    }
                    sx={{ flex: '1 1 140px' }}
                  />
                  <Button
                    size="small"
                    startIcon={<AddRounded />}
                    disabled={!newHost.domain.trim() || !newHost.ip.trim()}
                    onClick={addHostOverride}
                  >
                    {t('ap.network.add')}
                  </Button>
                </Stack>
                <FormControlLabel
                  control={
                    <Switch
                      size="small"
                      checked={draft.dns.logQueries}
                      onChange={(event) =>
                        updateDns({ logQueries: event.target.checked })
                      }
                    />
                  }
                  label={t('ap.network.dns.logQueries')}
                />
                <Typography variant="caption" color="text.secondary">
                  {t('ap.network.dns.logHint')}
                </Typography>
              </Stack>
            </SectionCard>

            <SectionCard
              icon={<RouterOutlined color="primary" fontSize="small" />}
              title={t('ap.network.dhcp.title')}
              subtitle={t('ap.network.dhcp.hint')}
            >
              <Stack spacing={2}>
                <Table size="small" sx={tableSx}>
                  <TableHead>
                    <TableRow>
                      <TableCell>{t('ap.network.dhcp.mac')}</TableCell>
                      <TableCell>{t('ap.network.dhcp.ip')}</TableCell>
                      <TableCell>{t('ap.network.dhcp.hostname')}</TableCell>
                      <TableCell align="right" />
                    </TableRow>
                  </TableHead>
                  <TableBody>
                    {draft.staticLeases.length === 0 ? (
                      <TableRow>
                        <TableCell colSpan={4} align="center">
                          <Typography
                            variant="body2"
                            color="text.secondary"
                            sx={{ py: 1 }}
                          >
                            {t('ap.network.empty')}
                          </Typography>
                        </TableCell>
                      </TableRow>
                    ) : (
                      draft.staticLeases.map((lease, index) => (
                        <TableRow key={lease.mac} hover>
                          <TableCell sx={mono}>{lease.mac}</TableCell>
                          <TableCell sx={mono}>{lease.ip}</TableCell>
                          <TableCell>{lease.hostname || '—'}</TableCell>
                          <TableCell align="right">
                            <IconButton
                              size="small"
                              onClick={() =>
                                setDraft({
                                  ...draft,
                                  staticLeases: draft.staticLeases.filter(
                                    (_, itemIndex) => itemIndex !== index,
                                  ),
                                })
                              }
                            >
                              <DeleteOutlineRounded fontSize="small" />
                            </IconButton>
                          </TableCell>
                        </TableRow>
                      ))
                    )}
                  </TableBody>
                </Table>
                <Stack direction="row" spacing={1} sx={{ flexWrap: 'wrap' }}>
                  <TextField
                    size="small"
                    label={t('ap.network.dhcp.mac')}
                    value={newLease.mac}
                    onChange={(event) =>
                      setNewLease({ ...newLease, mac: event.target.value })
                    }
                    sx={{ flex: '1 1 170px' }}
                  />
                  <TextField
                    size="small"
                    label={t('ap.network.dhcp.ip')}
                    value={newLease.ip}
                    onChange={(event) =>
                      setNewLease({ ...newLease, ip: event.target.value })
                    }
                    sx={{ flex: '1 1 130px' }}
                  />
                  <TextField
                    size="small"
                    label={t('ap.network.dhcp.hostname')}
                    value={newLease.hostname}
                    onChange={(event) =>
                      setNewLease({
                        ...newLease,
                        hostname: event.target.value,
                      })
                    }
                    sx={{ flex: '1 1 150px' }}
                  />
                  <Button
                    size="small"
                    startIcon={<AddRounded />}
                    disabled={!newLease.mac.trim() || !newLease.ip.trim()}
                    onClick={addStaticLease}
                  >
                    {t('ap.network.add')}
                  </Button>
                </Stack>
              </Stack>
            </SectionCard>

            <SectionCard
              icon={<SecurityOutlined color="primary" fontSize="small" />}
              title={t('ap.network.access.title')}
              subtitle={t('ap.network.access.hint')}
            >
              <Stack spacing={1.5}>
                <Typography variant="subtitle2">
                  {t('ap.network.access.blocked')}
                </Typography>
                <Stack
                  direction="row"
                  spacing={1}
                  sx={{ flexWrap: 'wrap', alignItems: 'center' }}
                >
                  {draft.access.blockedMacs.length === 0 ? (
                    <Typography variant="body2" color="text.secondary">
                      {t('ap.network.access.empty')}
                    </Typography>
                  ) : (
                    draft.access.blockedMacs.map((mac) => (
                      <Chip
                        key={mac}
                        label={mac}
                        onDelete={() =>
                          updateAccess({
                            blockedMacs: draft.access.blockedMacs.filter(
                              (item) => item !== mac,
                            ),
                          })
                        }
                        sx={mono}
                      />
                    ))
                  )}
                </Stack>
                <Stack
                  direction="row"
                  spacing={1}
                  sx={{ alignItems: 'center' }}
                >
                  <TextField
                    size="small"
                    label={t('ap.network.access.mac')}
                    value={newBlockedMac}
                    onChange={(event) => setNewBlockedMac(event.target.value)}
                    sx={{ flex: '1 1 220px' }}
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
              </Stack>
            </SectionCard>

            <SectionCard
              icon={<BugReportOutlined color="primary" fontSize="small" />}
              title={t('ap.network.traffic.title')}
              subtitle={t('ap.network.traffic.hint')}
            >
              <Stack spacing={1.5}>
                <FormControlLabel
                  control={
                    <Switch
                      size="small"
                      checked={draft.capture.enabled}
                      onChange={(event) =>
                        updateCapture({ enabled: event.target.checked })
                      }
                    />
                  }
                  label={t('ap.network.traffic.enabled')}
                />
                <Grid container spacing={2}>
                  <Grid size={{ xs: 12, md: 6 }}>
                    <Stack spacing={1}>
                      <FormControlLabel
                        control={
                          <Switch
                            size="small"
                            checked={draft.capture.mitmEnabled}
                            disabled={!draft.capture.enabled}
                            onChange={(event) =>
                              updateCapture({
                                mitmEnabled: event.target.checked,
                              })
                            }
                          />
                        }
                        label={t('ap.network.traffic.mitm')}
                      />
                      <TextField
                        size="small"
                        type="number"
                        label={t('ap.network.traffic.mitmPort')}
                        value={draft.capture.mitmPort}
                        disabled={
                          !draft.capture.enabled || !draft.capture.mitmEnabled
                        }
                        onChange={(event) =>
                          updateCapture({
                            mitmPort: Number(event.target.value) || 8080,
                          })
                        }
                      />
                    </Stack>
                  </Grid>
                  <Grid size={{ xs: 12, md: 6 }}>
                    <Stack spacing={1}>
                      <FormControlLabel
                        control={
                          <Switch
                            size="small"
                            checked={draft.capture.blockQuic}
                            disabled={!draft.capture.enabled}
                            onChange={(event) =>
                              updateCapture({ blockQuic: event.target.checked })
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
                            disabled={!draft.capture.enabled}
                            onChange={(event) =>
                              updateCapture({ blockDot: event.target.checked })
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
                            disabled={!draft.capture.enabled}
                            onChange={(event) =>
                              updateCapture({ blockDoh: event.target.checked })
                            }
                          />
                        }
                        label={t('ap.network.traffic.blockDoh')}
                      />
                    </Stack>
                  </Grid>
                </Grid>
                <Alert severity="warning" sx={{ py: 0.5 }}>
                  {t('ap.network.traffic.mitmWarning')}
                </Alert>
                <Typography variant="caption" color="text.secondary">
                  {t('ap.network.traffic.caNote')}
                </Typography>
              </Stack>
            </SectionCard>

            <Alert severity="info" sx={{ py: 0.5 }}>
              {t('ap.network.saveHint')}
            </Alert>

            <Stack direction="row" sx={{ justifyContent: 'flex-end' }}>
              <Button
                size="small"
                variant="contained"
                disabled={loading}
                onClick={() => void handleSave()}
              >
                {t('ap.page.actions.save')}
              </Button>
            </Stack>
          </>
        )}
      </Stack>

      <Dialog
        open={Boolean(selectedWifi)}
        onClose={() => setSelectedWifi(null)}
        maxWidth="sm"
        fullWidth
      >
        <DialogTitle>{t('ap.fingerprint.title')}</DialogTitle>
        <DialogContent dividers>
          {selectedWifi && (
            <Stack spacing={1.5}>
              <Stack direction="row" spacing={1} sx={{ alignItems: 'center' }}>
                <WifiOutlined color="primary" />
                <Typography variant="subtitle1" sx={{ fontWeight: 600 }}>
                  {ssidLabel(selectedWifi)}
                </Typography>
                {selectedWifi.hidden && (
                  <Chip
                    size="small"
                    variant="outlined"
                    label={t('ap.environment.hidden')}
                  />
                )}
              </Stack>
              <Divider />
              <Grid container spacing={1.5}>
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
                <Grid size={{ xs: 6 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.fingerprint.fields.countryWidth')}
                  </Typography>
                  <Typography sx={mono}>
                    {selectedWifi.countryCode} · {selectedWifi.channelWidth}
                  </Typography>
                </Grid>
                <Grid size={{ xs: 12 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.fingerprint.fields.ies')}
                  </Typography>
                  <Typography variant="body2" sx={{ wordBreak: 'break-all' }}>
                    {selectedWifi.vendorIeSummary}
                  </Typography>
                </Grid>
                <Grid size={{ xs: 6 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.fingerprint.fields.wps')}
                  </Typography>
                  <Typography variant="body2">
                    {selectedWifi.wpsInfo}
                  </Typography>
                </Grid>
                <Grid size={{ xs: 6 }}>
                  <Typography variant="caption" color="text.secondary">
                    {t('ap.fingerprint.fields.lastSeen')}
                  </Typography>
                  <Typography variant="body2">
                    {selectedWifi.lastSeen}
                  </Typography>
                </Grid>
              </Grid>
            </Stack>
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
