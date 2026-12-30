<script>
  import { tip } from '../ui/tooltip.svelte.js';
  // Groups of the domain: the list, and the quick look over it (?sel=<group>; there is no page of a group, so the quick look is the whole view) (members, the shares the group is entered on). The share access is READ ONLY here:
  // permissions are edited on the share itself (decision 4 of ); a row links to the share.
  import { poll, rows } from '../data.svelte.js';
  import { go } from '../route.svelte.js';
  import { selected, select, close } from '../selection.svelte.js';
  import { route } from '../route.svelte.js';
  import { sharesPath } from '../pools.svelte.js';
  import { takeSelection, setSelection } from '../select.svelte.js';
  import { openPlan, openCreate } from '../ui.svelte.js';
  import { rowstate } from '../rowstate.svelte.js';
  import ErrorNote from '../ui/ErrorNote.svelte';
  import { groupPending, groupFailed } from './rows.js';
  import NewGroup from '../forms/users/NewGroup.svelte';
  import Membership from '../forms/users/Membership.svelte';
  import EditGroup from '../forms/users/EditGroup.svelte';
  import GroupShares from './identity/GroupShares.svelte';
  import Table from '../shell/Table.svelte';
  import PageHeader from '../shell/PageHeader.svelte';
  import PageState from '../shell/PageState.svelte';
  import Button from '../ui/Button.svelte';
  import QuickLook from '../ui/QuickLook.svelte';
  import Kv from '../ui/Kv.svelte';
  import Chip from '../ui/Chip.svelte';
  import { Card, Muted, StatusDot, Row } from '../ui/index.js';

  const list = poll('/api/sys/users/groups', 30000);
  const selName = $derived(selected());
  const tab = $derived(route.query.tab === 'access' ? 'access' : 'info');   // the tab of the quick look is in the address
  const setTab = (t) => { if (selName && t !== tab) select(selName, { tab: t }); };
  // a search result asks for a group with setSelection (select.svelte.js): it becomes ?sel= here
  $effect(() => { const n = takeSelection('groups'); if (n) select(n); });

  const ulist = poll('/api/sys/users/list', 30000);
  const userNames = $derived(rows(ulist).map((r) => r[0]));
  const builtin = (n) => /^(domain (users|admins|guests|computers|controllers)|administrators|schema admins|enterprise admins)$/i.test(n);
  // name, members (comma separated)
  const groups = $derived(rows(list).map((r) => ({ name: r[0], members: (r[1] ?? '').split(',').map((m) => m.trim()).filter(Boolean) })));
  const doing = (g) => groupPending(g.name, rowstate.pending);
  const failure = (g) => (doing(g) ? null : groupFailed(g.name, rowstate.failed));
  const sel = $derived(groups.find((g) => g.name === selName));

  // share, level, via (the entries made for the group itself)
  const acc = poll(() => (sel ? `/api/sys/users/group-access/${encodeURIComponent(sel.name)}` : ''), 30000, 'shares-overview');
  const reach = $derived(rows(acc).map((r) => ({ share: r[0], level: r[1], via: r[2] })));
  // field, value of the opened group ("-" = empty)
  const det = poll(() => (sel ? `/api/sys/users/group-details/${encodeURIComponent(sel.name)}` : ''), 30000, 'users-groups');
  const descr = $derived((() => { const v = rows(det).find((r) => r[0] === 'description')?.[1]; return v && v !== '-' ? v : ''; })());
  const reachColumns =[{ key: 'share', label: 'Share' }, { key: 'level', label: 'Level' }, { key: 'via', label: 'Through' }];
  const toShare = (s) => { setSelection('shares', s); go(sharesPath()); };

  const columns = [
    { key: 'name', label: 'Group' }, { key: 'count', label: 'Members', sort: 'num', align: 'right', value: (g) => g.members.length },
    { key: 'members', label: 'Who', optional: true, value: (g) => g.members.join(', ') }, { key: 'shares', label: 'Shares', sort: false, optional: true },
  ];
</script>

<PageHeader title="Groups" sub="Who is in which group, and which shares a group is entered on.">
  {#snippet actions()}
    <Button need="admin" icon="arrows-clockwise" busy={rowstate.pending('users', ['all', 'flush'])} busyLabel="Flushing…" tooltip={'Make the file server forget cached users and groups'} onclick={() => openPlan('users', ['all', 'flush'], 'Flush caches')}>Flush caches</Button>
    <Button need="admin" variant="primary" tooltip={'Create a group of users'} onclick={() => openCreate(NewGroup, { existing: groups.map((g) => g.name) })}><i class="ph ph-plus"></i>New group</Button>
  {/snippet}
</PageHeader>

<PageState loading={!list.loaded} error={list.error?.message} hasData={list.data != null} empty={list.loaded && !groups.length}
           emptyIcon="users-four" emptyTitle="No groups" emptyText="The domain controller (dc1) may be down, or the storage is locked. Otherwise add the first group.">
  {#snippet emptyAction()}<Button need="admin" variant="primary" tooltip={'Create a group of users'} onclick={() => openCreate(NewGroup, { existing: [] })}><i class="ph ph-plus"></i>New group</Button>{/snippet}
  <div style="position:relative">
      <Card style="padding:0">
        <Table id="groups" {columns} rows={groups} key="name" selected={sel?.name} onrow={(g) => select(g.name)}>
          {#snippet cell(g, col)}
            {#if col.key === 'name'}<b>{g.name}</b>{#if doing(g)} <Muted><i class="ph ph-circle-notch spin"></i> {doing(g)}…</Muted>{:else if failure(g)} <Chip tone="bad">failed</Chip>{/if}
            {:else if col.key === 'count'}{g.members.length}
            {:else if col.key === 'members'}<Muted>{g.members.join(', ') || '—'}</Muted>
            {:else}<Muted><GroupShares name={g.name} /></Muted>{/if}
          {/snippet}
        </Table>
      </Card>
      {#if sel}
        <QuickLook title={sel.name} chip={builtin(sel.name) ? 'built in' : ''} rowKey={sel.name} bind:tab={() => tab, setTab} onclose={close} tabs={[{ id: 'info', label: 'Members' }, { id: 'access', label: 'Shares' }]}>
          {#snippet children(t)}
            {#if failure(sel)}<ErrorNote error={failure(sel).error} ondismiss={() => rowstate.dismiss(failure(sel).id)} />{/if}
            {#if t === 'access'}
              <Table id="reach" columns={reachColumns} rows={reach} key="share" loading={!acc.loaded} empty={acc.loaded ? (acc.error ? 'The access could not be read.' : 'The group is on no share.') : 'Loading…'}>
                {#snippet cell(r, col)}
                  {#if col.key === 'share'}<button class="link-btn" use:tip={'Permissions are edited on the share'} onclick={() => toShare(r.share)}>{r.share}</button>
                  {:else if col.key === 'level'}<Chip>{r.level}</Chip>
                  {:else}<Muted>{r.via}</Muted>{/if}
                {/snippet}
              </Table>
              <Muted as="p" style="padding:10px 16px">Read only. Change who may reach a share on the share itself (its Permissions tab).</Muted>
            {:else}
              <Kv cols={1} items={[{ k: 'Description', v: descr }, { k: 'Members', v: sel.members.join(', ') }]} />
            {/if}
          {/snippet}
          {#snippet actions()}
            <Button need="admin" disabled={builtin(sel.name)} tooltip={builtin(sel.name) ? 'A built-in group cannot be edited' : 'Change the description'} onclick={() => openCreate(EditGroup, { name: sel.name })}><i class="ph ph-pencil-simple"></i>Edit</Button>
            <Button need="admin" disabled={sel.name.toLowerCase() === 'domain users'} tooltip={'Choose the members'} onclick={() => openCreate(Membership, { subject: 'group', name: sel.name, have: sel.members, options: userNames })}><i class="ph ph-user-plus"></i>Members</Button>
            <Button need="admin" variant="danger" icon="trash" disabled={builtin(sel.name)} busy={rowstate.pending('users', [sel.name, 'group-delete'])} busyLabel="Deleting…" tooltip={builtin(sel.name) ? 'A built-in group cannot be deleted' : 'Delete the group (cannot be undone; you type the name)'}
              onclick={() => openPlan('users', [sel.name, 'group-delete'], `Delete ${sel.name}`)}>Delete</Button>
          {/snippet}
        </QuickLook>
      {:else if selName && list.loaded}
        <QuickLook title={selName} onclose={close}><Muted as="p" style="padding:12px 16px;margin:0">No group called “{selName}” exists. It may have been deleted or renamed.</Muted></QuickLook>
      {/if}
  </div>
</PageState>
