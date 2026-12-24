SELECT user_id,
       count(*) FILTER (WHERE event = 'login') AS logins,
       max(created_at) AS last_seen
FROM usage_events
WHERE created_at >= date_trunc('month', now()) - interval '1 month'
GROUP BY user_id;
