-- revision: 0043_chat_rooms
-- Draft converted from versions/0043_chat_rooms.py downgrade() by tools/alembic_to_sql.mjs. UNVERIFIED.
DROP POLICY org_peer_avatar ON identity.user_avatars;

DROP TABLE collaboration.chat_contact_requests, collaboration.chat_contacts,
      collaboration.chat_attachments, collaboration.chat_pins, collaboration.chat_reactions,
      collaboration.chat_messages, collaboration.chat_room_members, collaboration.chat_rooms;

DROP FUNCTION collaboration.publish_chat_room();

DROP FUNCTION collaboration.publish_chat_request();

DROP FUNCTION collaboration.publish_chat_contact();
