<script lang="ts">
  import type { AppNotification } from "../types/domain";

  let { notifications }: { notifications: AppNotification[] } = $props();
</script>

{#if notifications.length > 0}
  <section class="notifications" aria-label="Notifications">
    {#each notifications as notification}
      <article class={`notification notification--${notification.level}`}>
        <strong>{notification.message}</strong>
        {#if notification.detail}
          <small>{notification.detail}</small>
        {/if}
      </article>
    {/each}
  </section>
{/if}
