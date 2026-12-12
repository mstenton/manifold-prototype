//! §3.2 "The registry". Core holds the registry and owns nothing in it —
//! these types let a Provider or Adapter name a registration without
//! depending on Core, since Core depends on them and a reverse dependency
//! would be a cycle. The instance lives in Core; the types live here.

use std::collections::BTreeMap;

use crate::{
    ActionId, AttributeName, Facet, RelationName, RequestKind, ScopeName, SubscriptionName,
};

/// Which `Attribute` variant a name must hold. Mirrors `Attribute`'s
/// variants without their values: declaring `path` obliges the shape
/// `Text`, not any particular path string.
///
/// Units are deliberately not part of this shape and are not validated
/// anywhere in this module. Whether `Unit` should be registered like a
/// name, or fixed as a closed framework enum, is undecided — so an
/// `Integer` attribute's unit is accepted as-is regardless of what, if
/// anything, is registered under that name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttributeShape {
    Text,
    Integer,
    Path,
}

/// What a facet obliges (§3.2): nothing, or a named attribute of a given
/// shape. Declaring `container` obliges nothing; declaring `path` obliges
/// the Provider to carry a `path` attribute shaped `Text`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FacetContract {
    None,
    RequiresAttribute {
        name: AttributeName,
        shape: AttributeShape,
    },
}

/// A load-time programming or configuration error: a conflicting
/// re-registration, or a lookup of a name nothing has registered.
///
/// Distinct from `Unavailable` (§11.5) on purpose. Unavailability is a
/// runtime condition — an action's premise not holding, a preview that
/// will not load — and reaches the user. A registry conflict is caught
/// before anything runs and never reaches the user in that form; sharing
/// one vocabulary between the two would blur a programming error into a
/// runtime state that has its own, differently-shaped, meaning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    UnregisteredFacet(Facet),
    ConflictingFacet {
        facet: Facet,
        existing: FacetContract,
        attempted: FacetContract,
    },
    UnregisteredAttributeName(AttributeName),
    UnregisteredRelationName(RelationName),
    ConflictingAttributeName {
        name: AttributeName,
        existing: AttributeShape,
        attempted: AttributeShape,
    },
    UnregisteredRequestKind(RequestKind),
    UnregisteredSubscriptionName(SubscriptionName),
    ConflictingScopeName {
        scope: ScopeName,
    },
    /// Two Adapters claimed the default action (§4.3) for the same kind.
    /// Named the same way a facet conflict is: the kind, and both
    /// claimants — because this is the same shape of disagreement (two
    /// roles disagreeing about what a name means), not a new failure
    /// mode that needs its own resolution rule.
    ConflictingDefaultAction {
        kind: String,
        existing: ActionId,
        attempted: ActionId,
    },
}

/// A scope's face in the `@` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopeCard {
    pub glyph: String,
    pub name: String,
}

impl ScopeCard {
    pub fn new(glyph: &str, name: &str) -> Self {
        Self {
            glyph: glyph.to_string(),
            name: name.to_string(),
        }
    }
}

/// What a Provider or Adapter declares it needs registered (§3.2:
/// "whoever needs a facet first registers it"). Narrow on purpose: only
/// the vocabulary names this role needs, with their contracts. A Provider's
/// optional scope is its registered domain identity (§8, §12); it is not a
/// declaration of sections, qualifiers, or completion sources.
#[derive(Debug, Clone, Default)]
pub struct Registrations {
    pub facets: Vec<(Facet, FacetContract)>,
    pub attribute_names: Vec<(AttributeName, AttributeShape)>,
    /// Attribute names whose values are resolved only for presented cards.
    pub lazy_attribute_names: Vec<AttributeName>,
    pub relation_names: Vec<RelationName>,
    pub scope: Option<ScopeName>,
    /// How the scope's card looks when `@` offers it: a glyph and a name to
    /// read. The `@name` that is typed stays beneath as the syntax.
    pub scope_card: Option<ScopeCard>,
    /// This domain answers only once addressed by its scope (§8.5). For
    /// content that must not surface in a search for something else.
    pub addressed_only: bool,
    /// This domain lists, beside its own Items, what the other Providers say is
    /// standing (`Presents::standing`): things that exist while something is
    /// happening, such as a track playing. The bar's is the one that does.
    pub lists_standing: bool,
}

/// The registry itself (§3.2): a symbol table. It knows a name has been
/// registered and can reject a conflicting one, without knowing what the
/// name means — it stores contracts, it does not interpret them.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    facets: BTreeMap<Facet, FacetContract>,
    attribute_names: BTreeMap<AttributeName, AttributeShape>,
    lazy_attribute_names: BTreeMap<AttributeName, ()>,
    relation_names: BTreeMap<RelationName, ()>,
    request_kinds: BTreeMap<RequestKind, ()>,
    subscription_names: BTreeMap<SubscriptionName, ()>,
    scope_names: BTreeMap<ScopeName, ()>,
    /// Which action is the default for a kind (§3.2, §4.3). Keyed on the
    /// bare kind string, the same way `Item::kind` carries it — this is
    /// not a vocabulary Core interprets, only one more name it can reject
    /// a conflicting claim about.
    default_actions: BTreeMap<String, ActionId>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// First registration defines the contract. A later registration of
    /// the same facet is permitted only if the contract is identical.
    pub fn register_facet(
        &mut self,
        facet: Facet,
        contract: FacetContract,
    ) -> Result<(), RegistryError> {
        match self.facets.get(&facet) {
            None => {
                self.facets.insert(facet, contract);
                Ok(())
            }
            Some(existing) if *existing == contract => Ok(()),
            Some(existing) => Err(RegistryError::ConflictingFacet {
                facet,
                existing: existing.clone(),
                attempted: contract,
            }),
        }
    }

    pub fn lookup_facet(&self, facet: &Facet) -> Result<&FacetContract, RegistryError> {
        self.facets
            .get(facet)
            .ok_or_else(|| RegistryError::UnregisteredFacet(facet.clone()))
    }

    /// First registration defines which `Attribute` variant the name must
    /// hold. A later registration of the same name is permitted only if
    /// the shape is identical.
    pub fn register_attribute_name(
        &mut self,
        name: AttributeName,
        shape: AttributeShape,
    ) -> Result<(), RegistryError> {
        match self.attribute_names.get(&name) {
            None => {
                self.attribute_names.insert(name, shape);
                Ok(())
            }
            Some(existing) if *existing == shape => Ok(()),
            Some(existing) => Err(RegistryError::ConflictingAttributeName {
                name,
                existing: *existing,
                attempted: shape,
            }),
        }
    }

    pub fn lookup_attribute_name(
        &self,
        name: &AttributeName,
    ) -> Result<&AttributeShape, RegistryError> {
        self.attribute_names
            .get(name)
            .ok_or_else(|| RegistryError::UnregisteredAttributeName(name.clone()))
    }

    /// Marks a registered name lazy. The name, rather than an individual
    /// value, defines when its values may be resolved.
    pub fn register_lazy_attribute_name(
        &mut self,
        name: AttributeName,
    ) -> Result<(), RegistryError> {
        self.lookup_attribute_name(&name)?;
        self.lazy_attribute_names.insert(name, ());
        Ok(())
    }

    pub fn is_lazy_attribute_name(&self, name: &AttributeName) -> bool {
        self.lazy_attribute_names.contains_key(name)
    }

    pub fn lazy_attribute_names(&self) -> impl Iterator<Item = &AttributeName> {
        self.lazy_attribute_names.keys()
    }

    pub fn register_relation_name(&mut self, name: RelationName) -> Result<(), RegistryError> {
        self.relation_names.insert(name, ());
        Ok(())
    }

    pub fn lookup_relation_name(&self, name: &RelationName) -> Result<(), RegistryError> {
        self.relation_names
            .get(name)
            .map(|_| ())
            .ok_or_else(|| RegistryError::UnregisteredRelationName(name.clone()))
    }

    /// Declares a request kind an Integrator serves or probes. Unlike a
    /// facet, request kinds have no contract beyond the name itself, so a
    /// repeated declaration is agreement.
    pub fn register_request_kind(&mut self, kind: RequestKind) -> Result<(), RegistryError> {
        self.request_kinds.insert(kind, ());
        Ok(())
    }

    pub fn lookup_request_kind(&self, kind: &RequestKind) -> Result<(), RegistryError> {
        self.request_kinds
            .get(kind)
            .map(|_| ())
            .ok_or_else(|| RegistryError::UnregisteredRequestKind(kind.clone()))
    }

    /// Declares a live-value name served by an Integrator (§6.2, §10.5).
    pub fn register_subscription_name(&mut self, name: SubscriptionName) {
        self.subscription_names.insert(name, ());
    }

    pub fn lookup_subscription_name(&self, name: &SubscriptionName) -> Result<(), RegistryError> {
        self.subscription_names
            .get(name)
            .map(|_| ())
            .ok_or_else(|| RegistryError::UnregisteredSubscriptionName(name.clone()))
    }

    /// Claims a Provider domain name for scope addressing (§8, §12). Unlike
    /// identical facet declarations, two claimants cannot agree here: each
    /// scope resolves to exactly one Provider.
    pub fn register_scope_name(&mut self, scope: ScopeName) -> Result<(), RegistryError> {
        if self.scope_names.insert(scope.clone(), ()).is_some() {
            return Err(RegistryError::ConflictingScopeName { scope });
        }
        Ok(())
    }

    /// Claims `action` as the default for `kind` (§4.3). First claim
    /// defines it; a later claim is permitted only if it names the same
    /// action — the same idempotent-on-agreement rule `register_facet`
    /// uses, since this is the same shape of thing: two roles converging
    /// on one answer is not a conflict, two roles disagreeing is.
    pub fn register_default_action(
        &mut self,
        kind: String,
        action: ActionId,
    ) -> Result<(), RegistryError> {
        match self.default_actions.get(&kind) {
            None => {
                self.default_actions.insert(kind, action);
                Ok(())
            }
            Some(existing) if *existing == action => Ok(()),
            Some(existing) => Err(RegistryError::ConflictingDefaultAction {
                kind,
                existing: existing.clone(),
                attempted: action,
            }),
        }
    }

    /// The default action for `kind`, if any Adapter claimed one (§4.3).
    /// `None` is not an error here, unlike `lookup_facet` — a kind with
    /// no default is the ordinary case §4.4 calls the fallback, not a
    /// programming mistake.
    pub fn lookup_default_action(&self, kind: &str) -> Option<&ActionId> {
        self.default_actions.get(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn facet_lookup_succeeds_after_registration() {
        let mut registry = Registry::new();
        registry
            .register_facet(Facet("container".into()), FacetContract::None)
            .unwrap();
        assert_eq!(
            registry.lookup_facet(&Facet("container".into())),
            Ok(&FacetContract::None)
        );
    }

    #[test]
    fn facet_reregistration_with_identical_contract_succeeds() {
        let mut registry = Registry::new();
        registry
            .register_facet(Facet("container".into()), FacetContract::None)
            .unwrap();
        registry
            .register_facet(Facet("container".into()), FacetContract::None)
            .unwrap();
    }

    #[test]
    fn facet_reregistration_with_different_contract_fails() {
        let mut registry = Registry::new();
        registry
            .register_facet(Facet("path".into()), FacetContract::None)
            .unwrap();
        let result = registry.register_facet(
            Facet("path".into()),
            FacetContract::RequiresAttribute {
                name: AttributeName("path".into()),
                shape: AttributeShape::Text,
            },
        );
        assert!(matches!(
            result,
            Err(RegistryError::ConflictingFacet { .. })
        ));
    }

    #[test]
    fn facet_lookup_of_unregistered_name_fails() {
        let registry = Registry::new();
        assert!(matches!(
            registry.lookup_facet(&Facet("path".into())),
            Err(RegistryError::UnregisteredFacet(_))
        ));
    }

    #[test]
    fn attribute_name_lookup_succeeds_after_registration() {
        let mut registry = Registry::new();
        registry
            .register_attribute_name(AttributeName("path".into()), AttributeShape::Text)
            .unwrap();
        assert_eq!(
            registry.lookup_attribute_name(&AttributeName("path".into())),
            Ok(&AttributeShape::Text)
        );
    }

    #[test]
    fn attribute_name_reregistration_with_identical_shape_succeeds() {
        let mut registry = Registry::new();
        registry
            .register_attribute_name(AttributeName("path".into()), AttributeShape::Text)
            .unwrap();
        registry
            .register_attribute_name(AttributeName("path".into()), AttributeShape::Text)
            .unwrap();
    }

    #[test]
    fn attribute_name_reregistration_with_different_shape_fails() {
        let mut registry = Registry::new();
        registry
            .register_attribute_name(AttributeName("path".into()), AttributeShape::Text)
            .unwrap();
    }

    #[test]
    fn attribute_name_lookup_of_unregistered_name_fails() {
        let registry = Registry::new();
        assert!(matches!(
            registry.lookup_attribute_name(&AttributeName("path".into())),
            Err(RegistryError::UnregisteredAttributeName(_))
        ));
    }

    #[test]
    fn request_kind_lookup_succeeds_after_registration() {
        let mut registry = Registry::new();
        registry
            .register_request_kind(RequestKind("worktree".into()))
            .unwrap();
        assert_eq!(
            registry.lookup_request_kind(&RequestKind("worktree".into())),
            Ok(())
        );
    }

    #[test]
    fn relation_name_lookup_of_unregistered_name_fails() {
        let registry = Registry::new();
        assert!(matches!(
            registry.lookup_relation_name(&RelationName::new("parent")),
            Err(RegistryError::UnregisteredRelationName(_))
        ));
    }

    #[test]
    fn request_kind_lookup_of_unregistered_name_fails() {
        let registry = Registry::new();
        assert!(matches!(
            registry.lookup_request_kind(&RequestKind("worktree".into())),
            Err(RegistryError::UnregisteredRequestKind(_))
        ));
    }
}
