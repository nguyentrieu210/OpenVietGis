from __future__ import annotations

from unittest.mock import Mock

import pytest

from openvietgis_api.config import OidcProviderSettings
from openvietgis_api.domains.identity.service import (
    ExternalIdentityClaims,
    IdentityConflictError,
    IdentityService,
)

CLAIMS = ExternalIdentityClaims(
    issuer="https://idm.example/oauth2/openid/ovg",
    subject="unmigrated-subject",
    display_name="Unmigrated",
    email=None,
    email_verified=False,
)


def test_unlinked_identity_is_refused_without_creating_a_user() -> None:
    repository = Mock()
    repository.find_by_external_identity.return_value = None
    service = IdentityService(repository, Mock())
    with pytest.raises(IdentityConflictError, match="not linked to an existing account"):
        service.login(CLAIMS, session_ttl_seconds=3600, create_unlinked_users=False)
    repository.create_user_with_identity.assert_not_called()
    repository.create_web_session.assert_not_called()


def test_default_still_provisions_a_new_user() -> None:
    repository = Mock()
    repository.find_by_external_identity.return_value = None
    result = IdentityService(repository, Mock()).login(CLAIMS, session_ttl_seconds=3600)
    repository.create_user_with_identity.assert_called_once()
    assert result.identity_link.subject == CLAIMS.subject


def test_provider_setting_defaults_to_existing_behaviour() -> None:
    base = {"issuer": "https://idm.example", "client_id": "ovg", "display_name": "IdM"}
    assert OidcProviderSettings(**base).require_existing_link is False
    assert OidcProviderSettings(**base, require_existing_link=True).require_existing_link
